#!/usr/bin/env python3
"""Export the data tables and experiment summary to one Excel workbook."""

from __future__ import annotations

from pathlib import Path

import pandas as pd

from common import DATA, OUTPUTS

OUT = OUTPUTS / "案例数据.xlsx"


def add_sheet(writer, name: str, df: pd.DataFrame, widths: dict[str, int] | None = None):
    df.to_excel(writer, sheet_name=name, index=False)
    sheet = writer.sheets[name]
    for i, column in enumerate(df.columns, start=1):
        width = (widths or {}).get(str(column), max(10, min(28, len(str(column)) * 2 + 4)))
        sheet.column_dimensions[chr(64 + i)].width = width


def main() -> None:
    OUTPUTS.mkdir(parents=True, exist_ok=True)
    files = {
        "商品SKU": DATA / "sku数据.csv",
        "包装耗材": DATA / "耗材数据.csv",
        "订单明细": DATA / "订单数据.csv",
    }
    summary_path = OUTPUTS / "summary_all.csv"
    six_path = DATA / "示例_六件" / "六件商品布局.csv"

    with pd.ExcelWriter(OUT, engine="openpyxl") as writer:
        note = pd.DataFrame(
            {
                "项目": ["数据集", "业务背景", "数据性质", "单位", "数据来源", "说明"],
                "内容": [
                    "家居日用品电商装箱教学案例",
                    "某家居日用品电商（虚构）",
                    "教学合成数据，不对应任何真实订单、商品或企业",
                    "长度 mm；体积 mm³；价格 元",
                    "项目随附可供参考的三张 CSV",
                    "运行 tools/run_all.sh 可重新生成结果、表格与图",
                ],
            }
        )
        add_sheet(writer, "说明", note, {"项目": 18, "内容": 80})
        for name, path in files.items():
            if path.exists():
                add_sheet(writer, name, pd.read_csv(path, encoding="utf-8-sig"))
        if summary_path.exists():
            add_sheet(writer, "运行汇总", pd.read_csv(summary_path, encoding="utf-8-sig"))
        if six_path.exists():
            add_sheet(writer, "六件示例", pd.read_csv(six_path, encoding="utf-8-sig"))
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
