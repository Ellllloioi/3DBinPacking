#!/usr/bin/env python3
"""Validate the hand-built six-item layout certificate."""

from __future__ import annotations

import sys

from common import six_item_metrics


def main() -> int:
    m = six_item_metrics()
    print(f"容器 {m['name']} = {'x'.join(map(str, m['dims']))} = {m['container_volume']} mm^3")
    print(f"商品总体积 = {m['volume']} mm^3")
    print(f"利用率 = {m['ratio'] * 100:.2f}%")
    print(f"最大端点 = {m['max_end']}")
    print(f"错误数 = {len(m['errors'])}")
    for error in m["errors"]:
        print("  -", error)
    return 1 if m["errors"] else 0


if __name__ == "__main__":
    sys.exit(main())
