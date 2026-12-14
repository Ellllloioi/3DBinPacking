#!/usr/bin/env python3
"""Build the result figures used by the project README."""

from __future__ import annotations

import math
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np

from common import (
    FIGURES,
    RESULTS,
    RUNS,
    load_prices,
    load_summary,
    run_metrics,
)


def save(fig, name: str) -> None:
    FIGURES.mkdir(parents=True, exist_ok=True)
    fig.savefig(FIGURES / f"{name}.png", bbox_inches="tight")
    fig.savefig(FIGURES / f"{name}.pdf", bbox_inches="tight")
    plt.close(fig)


def load_ratios(run_dir: str) -> list[float]:
    rows = load_summary(RESULTS / run_dir)
    return [float(r["实际装载率"]) * 100.0 for r in rows if r["完成"] == "true"]


def figure_hist() -> None:
    boxes = load_ratios("full_boxes")
    bags = load_ratios("full_boxes_bags")
    bins = np.linspace(40, 100, 61)
    fig, ax = plt.subplots(figsize=(6.4, 4.0))
    ax.hist(boxes, bins=bins, alpha=0.55, label="boxes only")
    ax.hist(bags, bins=bins, alpha=0.55, label="boxes + bags")
    ax.axvline(np.mean(boxes), color="C0", linestyle="--", linewidth=1)
    ax.axvline(np.mean(bags), color="C1", linestyle="--", linewidth=1)
    ax.set_xlabel("Per-order load ratio (%)")
    ax.set_ylabel("Orders")
    ax.set_title("Distribution of per-order load ratio")
    ax.legend()
    save(fig, "load_ratio_hist")


def figure_scatter() -> None:
    rows = load_summary(RESULTS / "full_boxes_bags")
    x = [float(r["箱子袋子上界"]) * 100.0 for r in rows if r["完成"] == "true"]
    y = [float(r["实际装载率"]) * 100.0 for r in rows if r["完成"] == "true"]
    kinds = ["bag" if r["类型"] == "袋" else "box" for r in rows if r["完成"] == "true"]
    fig, ax = plt.subplots(figsize=(5.2, 4.6))
    for kind, marker, color in (("box", "o", "C0"), ("bag", "^", "C1")):
        xs = [a for a, k in zip(x, kinds) if k == kind]
        ys = [b for b, k in zip(y, kinds) if k == kind]
        ax.scatter(xs, ys, s=12, alpha=0.55, marker=marker, label=kind, color=color)
    ax.plot([40, 100], [40, 100], color="0.4", linestyle="--", linewidth=1)
    ax.set_xlim(40, 100)
    ax.set_ylim(40, 100)
    ax.set_xlabel("Load-ratio upper bound (%)")
    ax.set_ylabel("Actual load ratio (%)")
    ax.set_title("Actual ratio vs. upper bound")
    ax.legend(title="Selected package")
    save(fig, "load_ratio_vs_upper")


def figure_param() -> None:
    metrics = [run_metrics(run, load_prices()) for run in RUNS if run["group"] == "param"]
    labels = [m["short_en"] for m in metrics]
    values = [m["avg_load"] * 100.0 for m in metrics]
    costs = [m["total_cost"] or math.nan for m in metrics]

    fig, (ax1, ax2) = plt.subplots(1, 2, figsize=(9.2, 3.8))
    bars = ax1.bar(labels, values, color="C0", alpha=0.8)
    ax1.set_ylabel("Average load ratio (%)")
    ax1.set_title("Load ratio by setting")
    ax1.set_ylim(0, 100)
    for bar, value in zip(bars, values):
        ax1.text(bar.get_x() + bar.get_width() / 2, value + 1, f"{value:.1f}", ha="center", fontsize=8)
    ax1.tick_params(axis="x", rotation=20)

    bars = ax2.bar(labels, costs, color="C1", alpha=0.8)
    ax2.set_ylabel("Total material cost (CNY)")
    ax2.set_title("Material cost by setting")
    for bar, value in zip(bars, costs):
        if not math.isnan(value):
            ax2.text(bar.get_x() + bar.get_width() / 2, value + 20, f"{value:.0f}", ha="center", fontsize=8)
    ax2.tick_params(axis="x", rotation=20)
    fig.tight_layout()
    save(fig, "param_comparison")


def figure_package_mix() -> None:
    selected = [
        m
        for m in (run_metrics(run, load_prices()) for run in RUNS)
        if m["key"] in {"full_boxes", "full_boxes_bags", "param_b16", "param_b16_no_bags"}
    ]
    labels = [m["short_en"] for m in selected]
    boxes = [m["boxes"] for m in selected]
    bags = [m["bags"] for m in selected]
    fig, ax = plt.subplots(figsize=(6.4, 3.8))
    ax.bar(labels, boxes, label="box")
    ax.bar(labels, bags, bottom=boxes, label="bag")
    ax.set_ylabel("Orders")
    ax.set_title("Package mix by setting")
    ax.legend()
    ax.tick_params(axis="x", rotation=20)
    save(fig, "package_mix")


def main() -> None:
    figure_hist()
    figure_scatter()
    figure_param()
    figure_package_mix()
    print(f"figures written to {FIGURES}")


if __name__ == "__main__":
    main()
