#!/usr/bin/env python3
"""Build the Markdown/LaTeX tables from the generated result files."""

from __future__ import annotations

import csv
from pathlib import Path

from common import (
    OUTPUTS,
    RUNS,
    TABLES,
    data_stats,
    flex_metrics,
    fmt_num,
    fmt_pct,
    load_prices,
    order0_metrics,
    run_metrics,
    six_item_metrics,
    write_md_table,
    write_tex_table,
)


def fmt_money(value: float | None) -> str:
    return "n/a" if value is None else f"{value:.1f}"


def case_rows(metrics: list[dict]) -> list[list[str]]:
    rows = []
    for m in metrics:
        rows.append(
            [
                m["label"],
                f"{m['orders']:,}",
                f"{m['completed']:,}/{m['orders']:,}",
                fmt_pct(m["avg_load"]),
                fmt_pct(m["avg_box_ub"]),
                fmt_pct(m["avg_bag_ub"]),
                fmt_num(m["gap_pp"], 2),
                fmt_num(m["avg_ms"], 1),
                fmt_num(m["wall_s"], 2),
                fmt_money(m["total_cost"]),
                f"{m['bags']:,}",
            ]
        )
    return rows


def param_rows(metrics: list[dict]) -> list[list[str]]:
    rows = []
    for m in metrics:
        rows.append(
            [
                m["label"],
                f"{m['completed']:,}/{m['orders']:,}",
                fmt_pct(m["avg_load"]),
                fmt_pct(m["relevant_ub"]),
                fmt_num(m["gap_pp"], 2),
                fmt_num(m["wall_s"], 2),
                fmt_money(m["total_cost"]),
                f"{m['bags']:,}",
                f"{m['fallback']:,}",
                f"{m['over3s']:,}",
            ]
        )
    return rows


def main() -> None:
    TABLES.mkdir(parents=True, exist_ok=True)
    prices = load_prices()
    metrics = [run_metrics(run, prices) for run in RUNS]
    by_key = {m["key"]: m for m in metrics}

    case = [by_key["full_boxes"], by_key["full_boxes_bags"]]
    case_header = [
        "数据/设置",
        "订单数",
        "完成",
        "平均装载率",
        "仅箱上界",
        "箱袋上界",
        "与相关上界差距/百分点",
        "平均逐单耗时/ms",
        "批量墙钟/s",
        "总费用/元",
        "袋装单",
    ]
    case_values = case_rows(case)
    write_md_table(TABLES / "case_results.md", case_header, case_values)
    write_tex_table(
        TABLES / "case_results.tex",
        "案例集批量结果",
        case_header,
        case_values,
        "lrrrrrrrrrr",
    )

    params = [by_key[r["key"]] for r in RUNS if r["group"] == "param"]
    param_header = [
        "设置",
        "完成",
        "平均装载率",
        "相关上界",
        "差距/百分点",
        "墙钟/s",
        "总费用/元",
        "袋装单",
        "回退单",
        "超 3 s 单",
    ]
    param_values = param_rows(params)
    write_md_table(TABLES / "param_results.md", param_header, param_values)
    write_tex_table(
        TABLES / "param_results.tex",
        "参数对照实验",
        param_header,
        param_values,
        "lrrrrrrrrr",
    )

    flex = flex_metrics()
    flex_header = ["指标", "刚性", "10%形变"]
    flex_values = [
        [
            "平均装载率（按形变后体积）",
            fmt_pct(flex["rigid_avg_load"]),
            fmt_pct(flex["deform_avg_load"]),
        ],
        [
            "平均原始体积当量比",
            fmt_pct(flex["rigid_avg_equivalent"]),
            fmt_pct(flex["deform_avg_equivalent"]),
        ],
        [
            "所选包装参照容积合计/$10^9$ mm$^3$",
            fmt_num(flex["rigid_volume"] / 1e9, 2),
            fmt_num(flex["deform_volume"] / 1e9, 2),
        ],
        [
            "总耗材费用/元",
            fmt_money(flex["rigid_cost"]),
            fmt_money(flex["deform_cost"]),
        ],
    ]
    write_md_table(TABLES / "flex_compare.md", flex_header, flex_values)
    write_tex_table(
        TABLES / "flex_compare.tex",
        "柔性对照：刚性商品与 10% 形变（固定 4 轮、束宽上限 16）",
        flex_header,
        flex_values,
        "lrr",
    )

    stats = data_stats()
    data_header = ["项目", "数值"]
    data_values = [
        ["订单数", f"{stats['orders']:,}"],
        ["订单行", f"{stats['order_rows']:,}"],
        ["商品件数", f"{stats['items']:,}"],
        ["SKU 数", f"{stats['skus']:,}"],
        ["包装数", f"{stats['packages']:,}（{stats['boxes']} 箱 + {stats['bags']} 袋）"],
        ["单订单件数", f"{stats['items_min']}--{stats['items_max']}"],
        ["单订单商品体积/mm³", f"{stats['volume_min']:,}--{stats['volume_max']:,}"],
        ["单订单商品体积中位数/mm³", f"{stats['volume_median']:,.0f}"],
    ]
    write_md_table(TABLES / "data_summary.md", data_header, data_values)
    write_tex_table(
        TABLES / "data_summary.tex",
        "案例数据规模",
        data_header,
        data_values,
        "lr",
    )

    six = six_item_metrics()
    six_header = ["项目", "数值"]
    six_values = [
        ["容器", six["name"]],
        ["容器内尺寸/mm", "×".join(map(str, six["dims"]))],
        ["容器体积/mm³", f"{six['container_volume']:,}"],
        ["商品总体积/mm³", f"{six['volume']:,}"],
        ["利用率", fmt_pct(six["ratio"])],
        ["最大端点/mm", "(" + ", ".join(map(str, six["max_end"])) + ")"],
        ["参考价格/元", fmt_num(six["price"], 2) if six["price"] is not None else "n/a"],
        ["校验错误数", str(len(six["errors"]))],
    ]
    write_md_table(TABLES / "six_item.md", six_header, six_values)
    write_tex_table(
        TABLES / "six_item.tex",
        "六件商品手工布局证书",
        six_header,
        six_values,
        "lr",
    )

    try:
        order0 = order0_metrics()
    except (FileNotFoundError, KeyError):
        order0 = None
    if order0 is not None:
        order_header = ["项目", "数值"]
        order_values = [
            ["商品件数", f"{order0['items']:,}"],
            ["SKU 种数", f"{order0['skus']:,}"],
            ["商品总体积/mm³", f"{order0['volume']:,}"],
            ["所选纸箱", order0["selected"]],
            ["实际装载率", fmt_pct(order0["selected_ratio"])],
            ["仅箱上界", fmt_pct(order0["box_ub"])],
            ["箱袋上界（D06）", fmt_pct(order0["bag_ub"])],
            [
                "D06 虚拟容器/mm",
                "×".join(map(str, order0["d06"]["dims"])),
            ],
            ["D06 参照容积/mm³", f"{order0['d06']['max_volume']:,}"],
            ["D07 虚拟容器/mm", "×".join(map(str, order0["d07"]["dims"]))],
            ["D07 参照容积/mm³", f"{order0['d07']['max_volume']:,}"],
        ]
        write_md_table(TABLES / "order0.md", order_header, order_values)
        write_tex_table(
            TABLES / "order0.tex",
            "订单 0 的选箱结果",
            order_header,
            order_values,
            "lr",
        )

    with (OUTPUTS / "summary_all.csv").open("w", encoding="utf-8-sig", newline="") as f:
        fields = [
            "key",
            "label",
            "kind",
            "group",
            "orders",
            "completed",
            "avg_load",
            "median_load",
            "min_load",
            "max_load",
            "avg_box_ub",
            "avg_bag_ub",
            "relevant_ub",
            "gap_pp",
            "avg_ms",
            "max_ms",
            "wall_s",
            "total_cost",
            "missing_price",
            "boxes",
            "bags",
            "fallback",
            "over3s",
            "block_truncated",
            "avg_rounds",
        ]
        writer = csv.DictWriter(f, fieldnames=fields)
        writer.writeheader()
        for m in metrics:
            row = {k: m[k] for k in fields}
            if row["total_cost"] is None:
                row["total_cost"] = ""
            writer.writerow(row)

    print(f"tables written to {TABLES}")


if __name__ == "__main__":
    main()
