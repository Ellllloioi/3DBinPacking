# tables/

由 `tools/make_tables.py` 生成。每张表同时提供 Markdown 和 LaTeX（booktabs）版本，可直接放入文档。LaTeX 表格需要 `\usepackage{booktabs}`；中文排版需要 ctex 或等价的中文环境。

| 文件 | 内容 |
|---|---|
| `case_results.md/.tex` | 仅纸箱 / 纸箱+袋子两组批量结果 |
| `param_results.md/.tex` | 五组参数对照（束宽、一般块、袋型） |
| `flex_compare.md/.tex` | 刚性与 10% 形变的柔性对照 |
| `data_summary.md/.tex` | 数据规模 |
| `six_item.md/.tex` | 六件手工布局证书 |
| `order0.md/.tex` | 订单 0 的选箱结果与 D06/D07 参照容积 |
| `../summary_all.csv` | 八组实验一行汇总 |
