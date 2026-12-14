#!/usr/bin/env python3
"""Independent verifier for the Rust result files.

This script does not import or call the Rust solver.  It reads the input
tables, the solver's ``solution.csv`` and ``summary.csv``, and checks:

* the order set and the single parcel number;
* SKU counts, rigid dimensions (and optional 10% deformation);
* the selected virtual box for a bag, the per-axis boundary and the bag seam;
* pairwise non-overlap;
* reference volume, reported load ratio and both load-ratio upper bounds;
* the selected material price and the total cost, when ``价格元`` is present.

Usage:
    python3 tools/verify_results.py --data data --results results/full_boxes ...
"""

from __future__ import annotations

import argparse
import math
import statistics
import sys
from collections import defaultdict
from functools import lru_cache
from pathlib import Path

from common import (
    DATA,
    RESULTS,
    RUNS,
    bag_max_volume,
    load_consumables,
    load_deformable,
    load_orders,
    load_sku,
    read_csv_auto,
)


def best_h(l: int, w: int) -> int:
    return max(range(1, min(l, w) + 1), key=lambda h: h * (l - h) * (w - h))


@lru_cache(None)
def catalog(kind: str, dims: tuple[int, int, int], start: int, step: int):
    """Return (reference volume, valid concrete variants) for a package."""
    if kind == "箱":
        return math.prod(dims), (dims,)
    a, b, _ = dims
    h0 = best_h(a, b)
    heights = sorted(set(range(start, min(a, b), step)) | {h0})
    variants = tuple((a - h, b - h, h) for h in heights)
    return (a - h0) * (b - h0) * h0, variants


def prepare_bounds(sku, consumables, orders, step):
    bounds = {}
    for oid, counts in orders.items():
        volume = sum(math.prod(sku[s]) * q for s, q in counts.items())
        need = tuple(
            map(max, zip(*(sorted(sku[s]) for s in counts)))
        )
        start = min(min(sku[s]) for s in counts)
        relaxed = {}
        screened = {}
        for name, pkg in consumables.items():
            den, variants = catalog(pkg["kind"], pkg["dims"], start, step)
            if den < volume:
                continue
            relaxed[name] = den
            if any(
                math.prod(v) >= volume
                and all(a >= b for a, b in zip(sorted(v), need))
                for v in variants
            ):
                screened[name] = den
        def pair(table):
            boxes = [v for n, v in table.items() if consumables[n]["kind"] == "箱"]
            return min(boxes), min(table.values())

        bounds[oid] = (volume, start, pair(relaxed), pair(screened))
    return bounds


def verify_one(result_dir: Path, sku, deformable, consumables, orders, bounds, step, allow_deform, allow_subset=False):
    summary_rows = read_csv_auto(result_dir / "summary.csv")
    summary = {}
    for row in summary_rows:
        oid = int(row["订单号"])
        if oid in summary:
            raise ValueError(f"{result_dir}: 重复汇总订单 {oid}")
        summary[oid] = row
    if allow_subset:
        if not set(summary) <= set(orders):
            raise ValueError(f"{result_dir}: 汇总包含输入中不存在的订单")
    elif set(summary) != set(orders):
        raise ValueError(f"{result_dir}: 汇总订单集合与输入不一致")

    placed = defaultdict(list)
    for row in read_csv_auto(result_dir / "solution.csv"):
        placed[int(row["订单号"])].append(
            (
                int(row["SKU"]),
                row["耗材名称"],
                row["包裹号"],
                tuple(int(row[k]) for k in ("xStart", "yStart", "zStart")),
                tuple(int(row[k]) for k in ("xEnd", "yEnd", "zEnd")),
            )
        )
    if allow_subset:
        if set(placed) != set(summary):
            raise ValueError(f"{result_dir}: 汇总与坐标的订单集合不一致")
    elif set(placed) != set(orders):
        raise ValueError(f"{result_dir}: 坐标订单集合与输入不一致")

    errors: list[str] = []
    ratios: list[float] = []
    times: list[float] = []
    cost = 0.0
    bags = fallback = 0
    box_cert = all_cert = 0
    item_total = 0

    for oid, items in placed.items():
        row = summary[oid]
        name = row["耗材名称"]
        if name not in consumables:
            errors.append(f"订单{oid}: 未知耗材 {name}")
            continue
        pkg = consumables[name]
        kind = pkg["kind"]
        container = tuple(int(row[k]) for k in ("箱长", "箱宽", "箱高"))
        den, variants = catalog(kind, pkg["dims"], bounds[oid][1], step)
        volume, _, weak, strong = bounds[oid]

        if row["完成"].strip().lower() != "true":
            errors.append(f"订单{oid}: 未完成")
        if row["类型"] != kind:
            errors.append(f"订单{oid}: 类型 {row['类型']} != {kind}")
        if container not in variants:
            errors.append(f"订单{oid}: 所选形态 {container} 不在合法集合中")
        if (int(row["最大体积"]), int(row["实际体积"]), int(row["装载体积"])) != (
            den,
            math.prod(container),
            sum(
                math.prod(sorted(b - a for a, b in zip(lo, hi)))
                for _, _, _, lo, hi in items
            ),
        ):
            errors.append(f"订单{oid}: 汇总体积字段不一致")
        if len({p for _, _, p, _, _ in items}) != 1:
            errors.append(f"订单{oid}: 包裹号不唯一")

        counts = defaultdict(int)
        boxes = []
        placed_volume = 0
        max_x = max_y = max_z = 0
        for sku_id, package, _, lo, hi in items:
            item_total += 1
            counts[sku_id] += 1
            if package != name:
                errors.append(f"订单{oid}: 坐标耗材 {package} != 汇总 {name}")
            dims = tuple(sorted(b - a for a, b in zip(lo, hi)))
            orig = tuple(sorted(sku[sku_id]))
            if allow_deform and deformable.get(sku_id, False):
                if any(d > o for d, o in zip(dims, orig)):
                    errors.append(f"订单{oid}: SKU{sku_id} 尺寸被放大")
                if any(d < math.floor(o * 0.9) for d, o in zip(dims, orig)):
                    errors.append(f"订单{oid}: SKU{sku_id} 形变超过 10%")
            elif dims != orig:
                errors.append(f"订单{oid}: SKU{sku_id} 刚性尺寸变化")
            if min(lo) < 0 or any(b > lim for b, lim in zip(hi, container)):
                errors.append(f"订单{oid}: SKU{sku_id} 越界")
            placed_volume += math.prod(dims)
            max_x = max(max_x, hi[0])
            max_y = max(max_y, hi[1])
            max_z = max(max_z, hi[2])
            boxes.append((*lo, *hi, sku_id))

        if counts != orders[oid]:
            errors.append(f"订单{oid}: SKU 件数不符")

        if kind == "袋":
            face_l, face_w, _ = pkg["dims"]
            if max_x + max_z > face_l or max_y + max_z > face_w:
                errors.append(f"订单{oid}: 袋口约束不满足")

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
                    errors.append(f"订单{oid}: SKU{a[6]}/{b[6]} 重叠")

        ratio = placed_volume / den
        for field in ("实际装载率", "仅箱子上界", "箱子袋子上界"):
            expected = {
                "实际装载率": ratio,
                "仅箱子上界": volume / weak[0],
                "箱子袋子上界": volume / weak[1],
            }[field]
            if abs(float(row[field]) - expected) > 1e-8:
                errors.append(f"订单{oid}: {field} 与重算不一致")

        price_text = (row.get("价格元") or "").strip()
        if price_text:
            price = float(price_text)
            if pkg["price"] is not None and abs(price - pkg["price"]) > 1e-9:
                errors.append(f"订单{oid}: 价格与耗材表不一致")
            cost += price
        elif pkg["price"] is not None:
            cost += pkg["price"]
        else:
            errors.append(f"订单{oid}: 缺少价格")

        ratios.append(ratio)
        times.append(float(row["耗时ms"]))
        bags += kind == "袋"
        fallback += row.get("使用贪心回退", "").strip().lower() == "true"
        box_cert += kind == "箱" and den == strong[0]
        all_cert += den == strong[1]

    print(
        f"{result_dir.name}: {len(summary)} 单，{item_total} 件，"
        f"均值 {statistics.mean(ratios):.4%}，"
        f"范围 {min(ratios):.4%}~{max(ratios):.4%}，"
        f"费用 {cost:.1f} 元，袋 {bags}，回退 {fallback}，"
        f"超 3000 ms {sum(t > 3000 for t in times)}，"
        f"平均/最大 {statistics.mean(times):.1f}/{max(times):.1f} ms，"
        f"纸箱达到仅箱界 {box_cert} 单，达到箱袋界 {all_cert} 单"
    )
    for error in errors[:50]:
        print("  -", error)
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data", type=Path, default=DATA)
    parser.add_argument("--results", type=Path, nargs="*", default=None)
    parser.add_argument("--step", type=int, default=4)
    parser.add_argument("--allow-deform", action="store_true")
    parser.add_argument("--allow-subset", action="store_true")
    args = parser.parse_args()

    sku = load_sku(args.data)
    deformable = load_deformable(args.data)
    consumables = load_consumables(args.data)
    orders = load_orders(args.data)
    bounds = prepare_bounds(sku, consumables, orders, args.step)

    dirs = args.results
    if dirs is None:
        # The default sweep covers rigid runs only.  The deformation run needs
        # --allow-deform and is verified explicitly (see tools/run_all.sh).
        dirs = [
            RESULTS / run["dir"]
            for run in RUNS
            if run["group"] != "flex" and (RESULTS / run["dir"]).exists()
        ]
    if not dirs:
        print("没有找到结果目录", file=sys.stderr)
        return 2

    all_errors = []
    for result_dir in dirs:
        all_errors.extend(
            verify_one(
                Path(result_dir),
                sku,
                deformable,
                consumables,
                orders,
                bounds,
                args.step,
                args.allow_deform,
                args.allow_subset,
            )
        )
    print(f"\n总计错误数：{len(all_errors)}")
    return 1 if all_errors else 0


if __name__ == "__main__":
    sys.exit(main())
