"""Shared paths, CSV helpers and experiment metrics for the packing project.

The scripts in this directory intentionally keep the solver and the analysis
separate: the Rust program writes CSV files, and these Python tools read those
files without importing any solver code.
"""

from __future__ import annotations

import csv
import math
import statistics
from collections import Counter, defaultdict
from pathlib import Path

PROJECT = Path(__file__).resolve().parent.parent
DATA = PROJECT / "data"
RESULTS = PROJECT / "results"
OUTPUTS = PROJECT / "outputs"
TABLES = OUTPUTS / "tables"
FIGURES = OUTPUTS / "figures"

RUNS = [
    {
        "key": "full_boxes",
        "dir": "full_boxes",
        "label": "仅纸箱（3,000 ms 软预算）",
        "short": "仅纸箱",
        "short_en": "boxes only",
        "kind": "boxes",
        "group": "case",
    },
    {
        "key": "full_boxes_bags",
        "dir": "full_boxes_bags",
        "label": "纸箱+袋子（3,000 ms 软预算）",
        "short": "纸箱+袋子",
        "short_en": "boxes+bags",
        "kind": "bags",
        "group": "case",
    },
    {
        "key": "param_b1",
        "dir": "param_b1",
        "label": "束宽上限 1",
        "short": "b=1",
        "short_en": "b=1",
        "kind": "bags",
        "group": "param",
    },
    {
        "key": "param_b4",
        "dir": "param_b4",
        "label": "束宽上限 4",
        "short": "b=4",
        "short_en": "b=4",
        "kind": "bags",
        "group": "param",
    },
    {
        "key": "param_b16",
        "dir": "param_b16",
        "label": "束宽上限 16",
        "short": "b=16",
        "short_en": "b=16",
        "kind": "bags",
        "group": "param",
    },
    {
        "key": "param_b16_no_general",
        "dir": "param_b16_no_general",
        "label": "关闭一般块（b=16）",
        "short": "无一般块",
        "short_en": "no general",
        "kind": "bags",
        "group": "param",
    },
    {
        "key": "param_b16_no_bags",
        "dir": "param_b16_no_bags",
        "label": "关闭袋型（b=16）",
        "short": "无袋型",
        "short_en": "no bags",
        "kind": "boxes",
        "group": "param",
    },
    {
        "key": "flex_deform",
        "dir": "flex_deform",
        "label": "10% 形变（固定 4 轮、b=16）",
        "short": "10% 形变",
        "short_en": "10% deformation",
        "kind": "bags",
        "group": "flex",
    },
]


def ensure_outputs() -> None:
    TABLES.mkdir(parents=True, exist_ok=True)
    FIGURES.mkdir(parents=True, exist_ok=True)


def read_csv_auto(path: Path) -> list[dict[str, str]]:
    """Read a CSV that may be UTF-8 (with or without BOM) or GBK."""
    last_error: Exception | None = None
    for encoding in ("utf-8-sig", "gbk"):
        try:
            with Path(path).open(encoding=encoding, newline="") as f:
                return list(csv.DictReader(f))
        except UnicodeDecodeError as exc:
            last_error = exc
    raise UnicodeDecodeError(
        "unknown", b"", 0, 1, f"cannot decode {path}: {last_error}"
    )


def load_prices(data_dir: Path = DATA) -> dict[str, float]:
    rows = read_csv_auto(Path(data_dir) / "耗材数据.csv")
    prices: dict[str, float] = {}
    for row in rows:
        value = (row.get("价格元") or "").strip()
        if value:
            prices[row["耗材名称"]] = float(value)
    return prices


def load_sku(data_dir: Path = DATA) -> dict[int, tuple[int, int, int]]:
    rows = read_csv_auto(Path(data_dir) / "sku数据.csv")
    return {
        int(row["SKU编码"]): (
            int(row["长"]),
            int(row["宽"]),
            int(row["高"]),
        )
        for row in rows
    }


def load_deformable(data_dir: Path = DATA) -> dict[int, bool]:
    rows = read_csv_auto(Path(data_dir) / "sku数据.csv")
    return {
        int(row["SKU编码"]): row.get("SKU是否可以变形", "0").strip() == "1"
        for row in rows
    }


def load_consumables(data_dir: Path = DATA) -> dict[str, dict]:
    rows = read_csv_auto(Path(data_dir) / "耗材数据.csv")
    out: dict[str, dict] = {}
    for row in rows:
        price = (row.get("价格元") or "").strip()
        out[row["耗材名称"]] = {
            "kind": row["耗材类型"],
            "dims": (int(row["长"]), int(row["宽"]), int(row["高"])),
            "price": float(price) if price else None,
        }
    return out


def load_orders(data_dir: Path = DATA) -> dict[int, Counter]:
    rows = read_csv_auto(Path(data_dir) / "订单数据.csv")
    orders: dict[int, Counter] = defaultdict(Counter)
    for row in rows:
        orders[int(row["订单号"])][int(row["SKU编码"])] += int(row["数量"])
    return dict(orders)


def load_summary(run_dir: Path) -> list[dict[str, str]]:
    return read_csv_auto(Path(run_dir) / "summary.csv")


def read_run_report(run_dir: Path) -> dict[str, float]:
    path = Path(run_dir) / "run_report.txt"
    if not path.exists():
        return {}
    values: dict[str, float] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if ":" not in line:
            continue
        key, value = line.split(":", 1)
        key = key.strip()
        value = value.strip()
        try:
            if key == "wall clock (s)":
                values["wall_s"] = float(value)
            elif key == "avg solve per order ms":
                values["avg_ms"] = float(value.split("(")[0])
            elif key == "block-set truncated":
                values["block_truncated"] = float(value.split()[0])
            elif key == "greedy fallback used":
                values["fallback"] = float(value.split()[0])
        except ValueError:
            continue
    return values


def run_metrics(run: dict, prices: dict[str, float] | None = None) -> dict:
    """Compute per-run metrics from summary.csv and run_report.txt."""
    run_dir = RESULTS / run["dir"]
    rows = load_summary(run_dir)
    report = read_run_report(run_dir)
    n = len(rows)
    solved = [r for r in rows if r["完成"].strip().lower() == "true"]
    ratios = [float(r["实际装载率"]) for r in solved]
    ub_boxes = [float(r["仅箱子上界"]) for r in rows if r["仅箱子上界"].strip()]
    ub_bags = [float(r["箱子袋子上界"]) for r in rows if r["箱子袋子上界"].strip()]
    times = [float(r["耗时ms"]) for r in rows]

    prices = prices or {}
    cost = 0.0
    missing_price = 0
    for row in solved:
        value = (row.get("价格元") or "").strip()
        if value:
            cost += float(value)
            continue
        price = prices.get(row["耗材名称"])
        if price is None:
            missing_price += 1
        else:
            cost += price

    avg_load = statistics.mean(ratios) if ratios else math.nan
    avg_box_ub = statistics.mean(ub_boxes) if ub_boxes else math.nan
    avg_bag_ub = statistics.mean(ub_bags) if ub_bags else math.nan
    relevant_ub = avg_box_ub if run["kind"] == "boxes" else avg_bag_ub

    return {
        "key": run["key"],
        "label": run["label"],
        "short": run["short"],
        "short_en": run["short_en"],
        "kind": run["kind"],
        "group": run["group"],
        "orders": n,
        "completed": len(solved),
        "avg_load": avg_load,
        "median_load": statistics.median(ratios) if ratios else math.nan,
        "min_load": min(ratios) if ratios else math.nan,
        "max_load": max(ratios) if ratios else math.nan,
        "avg_box_ub": avg_box_ub,
        "avg_bag_ub": avg_bag_ub,
        "relevant_ub": relevant_ub,
        "gap_pp": (relevant_ub - avg_load) * 100.0 if ratios else math.nan,
        "avg_ms": statistics.mean(times) if times else math.nan,
        "max_ms": max(times) if times else math.nan,
        "wall_s": report.get("wall_s", math.nan),
        "total_cost": cost if missing_price == 0 else None,
        "missing_price": missing_price,
        "boxes": sum(1 for r in solved if r["类型"] == "箱"),
        "bags": sum(1 for r in solved if r["类型"] == "袋"),
        "fallback": sum(
            1 for r in rows if r.get("使用贪心回退", "").strip().lower() == "true"
        ),
        "over3s": sum(1 for t in times if t > 3000.0),
        "block_truncated": int(report.get("block_truncated", 0)),
        "avg_rounds": statistics.mean(
            float(r["束轮次"]) for r in rows if r.get("束轮次", "").strip()
        )
        if rows
        else math.nan,
    }


def data_stats() -> dict:
    sku = load_sku()
    consumables = load_consumables()
    order_rows = read_csv_auto(DATA / "订单数据.csv")
    orders = load_orders()
    volumes = []
    item_counts = []
    for counts in orders.values():
        volumes.append(sum(sku[s][0] * sku[s][1] * sku[s][2] * q for s, q in counts.items()))
        item_counts.append(sum(counts.values()))
    return {
        "orders": len(orders),
        "order_rows": len(order_rows),
        "items": sum(item_counts),
        "skus": len(sku),
        "packages": len(consumables),
        "boxes": sum(1 for c in consumables.values() if c["kind"] == "箱"),
        "bags": sum(1 for c in consumables.values() if c["kind"] == "袋"),
        "items_min": min(item_counts),
        "items_max": max(item_counts),
        "volume_min": min(volumes),
        "volume_max": max(volumes),
        "volume_median": statistics.median(volumes),
    }


def bag_max_volume(l: int, w: int) -> int:
    return max(h * (l - h) * (w - h) for h in range(1, min(l, w) + 1))


def six_item_metrics() -> dict:
    """Validate the hand-built six-item certificate and return its metrics."""
    sku = load_sku()
    consumables = load_consumables()
    order = read_csv_auto(DATA / "示例_六件" / "六件商品订单.csv")
    layout = read_csv_auto(DATA / "示例_六件" / "六件商品布局.csv")
    expected = Counter({int(r["SKU编码"]): int(r["数量"]) for r in order})
    name = layout[0]["耗材名称"]
    pkg = consumables[name]
    l, w, h = pkg["dims"]

    errors: list[str] = []
    counts: Counter = Counter()
    boxes = []
    volume = 0
    max_end = (0, 0, 0)
    for row in layout:
        sku_id = int(row["SKU"])
        counts[sku_id] += 1
        lo = tuple(int(row[k]) for k in ("xStart", "yStart", "zStart"))
        hi = tuple(int(row[k]) for k in ("xEnd", "yEnd", "zEnd"))
        dims = tuple(sorted(b - a for a, b in zip(lo, hi)))
        if dims != tuple(sorted(sku[sku_id])):
            errors.append(f"SKU{sku_id}: 尺寸不符")
        if min(lo) < 0 or any(b > lim for b, lim in zip(hi, (l, w, h))):
            errors.append(f"SKU{sku_id}: 越界")
        volume += math.prod(dims)
        max_end = tuple(max(a, b) for a, b in zip(max_end, hi))
        boxes.append((*lo, *hi, sku_id))

    if counts != expected:
        errors.append(f"件数不符: {dict(counts)} != {dict(expected)}")

    boxes.sort()
    for i, a in enumerate(boxes):
        for b in boxes[i + 1 :]:
            if b[0] >= a[3]:
                break
            if (
                a[1] < b[4]
                and b[1] < a[4]
                and a[2] < b[5]
                and b[2] < a[5]
            ):
                errors.append(f"SKU{a[6]}/{b[6]}: 重叠")

    container_volume = l * w * h
    return {
        "name": name,
        "dims": (l, w, h),
        "container_volume": container_volume,
        "price": pkg["price"],
        "volume": volume,
        "ratio": volume / container_volume,
        "max_end": max_end,
        "errors": errors,
    }


def order0_metrics() -> dict:
    """Summarize order 0 and its box/bag reference volumes."""
    sku = load_sku()
    orders = load_orders()
    consumables = load_consumables()
    summary = {
        int(r["订单号"]): r
        for r in load_summary(RESULTS / "full_boxes_bags")
    }
    counts = orders[0]
    volume = sum(
        sku[s][0] * sku[s][1] * sku[s][2] * q for s, q in counts.items()
    )
    row = summary[0]

    def bag_ref(name: str) -> dict:
        l, w, _ = consumables[name]["dims"]
        best_h = max(range(1, min(l, w)), key=lambda h: h * (l - h) * (w - h))
        max_volume = best_h * (l - best_h) * (w - best_h)
        return {
            "name": name,
            "dims": (l - best_h, w - best_h, best_h),
            "max_volume": max_volume,
            "ratio": volume / max_volume if max_volume else math.nan,
        }

    return {
        "orders": len(counts),
        "items": sum(counts.values()),
        "skus": len(counts),
        "volume": volume,
        "selected": row["耗材名称"],
        "selected_ratio": float(row["实际装载率"]),
        "box_ub": float(row["仅箱子上界"]),
        "bag_ub": float(row["箱子袋子上界"]),
        "d06": bag_ref("云盒优选-平口防水袋D06"),
        "d07": bag_ref("云盒优选-平口防水袋D07"),
    }


def flex_metrics(
    rigid_dir: str = "param_b16",
    deform_dir: str = "flex_deform",
) -> dict:
    """Compare a rigid run with a deformation run under the same search settings."""
    sku = load_sku()
    orders = load_orders()
    original = {
        o: sum(sku[s][0] * sku[s][1] * sku[s][2] * q for s, q in counts.items())
        for o, counts in orders.items()
    }
    rigid = {int(r["订单号"]): r for r in load_summary(RESULTS / rigid_dir)}
    deform_rows = load_summary(RESULTS / deform_dir)
    deform = {int(r["订单号"]): r for r in deform_rows}

    def avg(key: str, rows: dict[int, dict[str, str]]) -> float:
        vals = [float(r[key]) for r in rows.values() if r.get(key, "").strip()]
        return statistics.mean(vals) if vals else math.nan

    def avg_equivalent(rows: dict[int, dict[str, str]]) -> float:
        vals = [
            original[o] / int(r["最大体积"])
            for o, r in rows.items()
            if original.get(o) and int(r["最大体积"]) > 0
        ]
        return statistics.mean(vals) if vals else math.nan

    def total_cost(rows: dict[int, dict[str, str]]) -> float:
        return sum(float(r["价格元"]) for r in rows.values() if r.get("价格元", "").strip())

    changed = [
        o
        for o in deform
        if o in rigid and int(deform[o]["最大体积"]) < int(rigid[o]["最大体积"])
    ]

    # Count compressed item instances from the per-item coordinate file, when
    # it is available (solution.csv is regenerated by the solver).
    solution_path = RESULTS / deform_dir / "solution.csv"
    compressed_items = 0
    compressed_orders: set[int] = set()
    if solution_path.exists():
        for row in read_csv_auto(solution_path):
            sku_id = int(row["SKU"])
            placed = sorted(
                (
                    int(row["xEnd"]) - int(row["xStart"]),
                    int(row["yEnd"]) - int(row["yStart"]),
                    int(row["zEnd"]) - int(row["zStart"]),
                )
            )
            if placed != sorted(sku[sku_id]):
                compressed_items += 1
                compressed_orders.add(int(row["订单号"]))

    equivalents = {
        o: original[o] / int(r["最大体积"])
        for o, r in deform.items()
        if original.get(o) and int(r["最大体积"]) > 0
    }
    return {
        "rigid_avg_load": avg("实际装载率", rigid),
        "deform_avg_load": avg("实际装载率", deform),
        "rigid_avg_equivalent": avg_equivalent(rigid),
        "deform_avg_equivalent": avg_equivalent(deform),
        "rigid_volume": sum(int(r["最大体积"]) for r in rigid.values()),
        "deform_volume": sum(int(r["最大体积"]) for r in deform.values()),
        "rigid_cost": total_cost(rigid),
        "deform_cost": total_cost(deform),
        "smaller_package_orders": len(changed),
        "unchanged_orders": len(deform) - len(changed),
        "compressed_items": compressed_items,
        "compressed_orders": len(compressed_orders),
        "over_100_orders": sum(1 for v in equivalents.values() if v > 1.0),
        "max_equivalent": max(equivalents.values()) if equivalents else math.nan,
    }


def fmt_pct(value: float) -> str:
    return f"{value * 100:.2f}%"


def fmt_num(value: float, digits: int = 1) -> str:
    return f"{value:.{digits}f}"


def write_md_table(path: Path, headers: list[str], rows: list[list[str]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "| " + " | ".join(headers) + " |",
        "|" + "|".join(["---"] * len(headers)) + "|",
    ]
    for row in rows:
        lines.append("| " + " | ".join(row) + " |")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def tex_escape(text: str) -> str:
    return (
        str(text)
        .replace("\\", r"\textbackslash{}")
        .replace("&", r"\&")
        .replace("%", r"\%")
        .replace("#", r"\#")
        .replace("_", r"\_")
        .replace("$", r"\$")
    )


def write_tex_table(
    path: Path,
    caption: str,
    headers: list[str],
    rows: list[list[str]],
    colspec: str,
) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        r"\begin{table}[htbp]",
        r"\centering",
        rf"\caption{{{tex_escape(caption)}}}",
        rf"\begin{{tabular}}{{{colspec}}}",
        r"\toprule",
        " & ".join(tex_escape(h) for h in headers) + r" \\",
        r"\midrule",
    ]
    for row in rows:
        lines.append(" & ".join(tex_escape(c) for c in row) + r" \\")
    lines += [r"\bottomrule", r"\end{tabular}", r"\end{table}"]
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
