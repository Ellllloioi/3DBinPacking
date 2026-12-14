# results/

本目录保存求解器输出。每个子目录对应一组实验：

| 目录 | 内容 |
|---|---|
| `full_boxes/` | 仅纸箱，3,000 ms/单 |
| `full_boxes_bags/` | 纸箱+袋子，3,000 ms/单 |
| `param_b1/` | 固定 4 轮，束宽上限 1 |
| `param_b4/` | 固定 4 轮，束宽上限 4 |
| `param_b16/` | 固定 4 轮，束宽上限 16 |
| `param_b16_no_general/` | 关闭一般块 |
| `param_b16_no_bags/` | 关闭袋型 |
| `flex_deform/` | 10% 形变，固定 4 轮、束宽上限 16 |

每个目录含：

- `solution.csv`：逐件坐标。体积较大，默认不纳入版本控制，运行 `tools/run_all.sh` 重新生成。
- `summary.csv`：逐单汇总。
- `run_report.txt`：整体汇总。
- `verification_errors.txt`：Rust 内部校验结果。

独立校验（需要先运行求解器生成 `solution.csv`；`tools/run_all.sh` 会自动完成）：

```bash
python3 tools/verify_results.py --data data --results results/full_boxes results/full_boxes_bags
```
