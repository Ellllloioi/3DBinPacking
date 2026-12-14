# 三维装箱案例：块构造束搜索参考实现

本仓库是教材第五章《三维装箱布局优化》的配套代码与实验数据。

本目录是一个**自包含**的教学项目：包含随附的合成案例数据、Rust 求解器、独立校验器、费用统计、表格与图生成工具。只保留这一个目录，就能完成“求解 → 校验 → 出表 → 出图”的全流程。

案例背景是家居日用品电商的订单包装：一张订单的全部商品装入同一个纸箱或平口防水袋，目标是在给定包装目录中找到能装下整单的较小包装。项目代码与数据均为教学用途，商品、包装、企业与订单均为虚构，不对应任何真实数据。

## 1. 快速开始

依赖：

- Rust 1.70+（`cargo`）
- Python 3.9+
- Python 包：`numpy`、`pandas`、`matplotlib`、`openpyxl`；可运行 `pip install -r requirements.txt`

```bash
cd 3DBinPacking_revise
pip install -r requirements.txt
cargo build --release
./tools/run_all.sh
```

`run_all.sh` 会依次完成：

1. 运行 9 个 Rust 单元测试并编译 release；
2. 运行 8 组实验（两组批量、五组参数对照和一组柔性对照）；
3. 用独立 Python 脚本校验所有坐标、尺寸、边界、重叠、装载率、上界与费用；
4. 生成 `outputs/tables/` 下的 Markdown/LaTeX 表格；
5. 生成 `outputs/figures/` 下的 PNG/PDF 图；
6. 生成 `outputs/案例数据.xlsx`。

完整 1000 单、10 线程大约需要 15–20 分钟。

只做冒烟测试：

```bash
cargo run --release -- --orders 5 --threads 5 --time-ms 1000 --out results/smoke
python3 tools/verify_results.py --data data --results results/smoke \
  --allow-subset --allow-deform
```

## 2. 目录结构

```text
3DBinPacking_revise/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── requirements.txt
├── data/                       # 随附的案例数据（可供参考）
│   ├── sku数据.csv
│   ├── 耗材数据.csv
│   ├── 订单数据.csv
│   ├── 数据说明.json
│   └── 示例_六件/              # 正文六件手工算例
├── src/                        # Rust 求解器
│   ├── main.rs                 # 命令行入口
│   ├── model.rs                # CSV 读取与价格字段
│   ├── container.rs            # 袋型转化、候选排序
│   ├── packer.rs               # 外层选箱
│   ├── block.rs                # 基本块/简单块/一般块
│   ├── state.rs                # 剩余空间与状态转移
│   ├── geometry.rs             # AABB 与 AABB 树
│   ├── eval.rs                 # 块评分、接触面积、浪费率
│   ├── beam.rs                 # 束搜索与双倍搜索
│   └── output.rs               # CSV 输出、校验、运行报告
├── tools/
│   ├── verify_results.py       # 独立严格校验（含袋型虚拟三边）
│   ├── verify_example.py       # 六件手工证书校验
│   ├── make_tables.py          # 生成 Markdown/LaTeX 表格
│   ├── make_figures.py         # 生成 PNG/PDF 图
│   ├── export_excel.py         # 生成 Excel 汇总
│   ├── common.py               # 路径、CSV、指标公共函数
│   └── run_all.sh              # 一键全流程
├── docs/
│   ├── 01_数据说明.md
│   ├── 02_算法说明.md
│   └── 03_实验与结果.md
├── results/                    # 求解结果（运行后生成）
│   ├── full_boxes/
│   ├── full_boxes_bags/
│   ├── param_b1/
│   ├── param_b4/
│   ├── param_b16/
│   ├── param_b16_no_general/
│   ├── param_b16_no_bags/
│   └── flex_deform/
└── outputs/
    ├── tables/                 # Markdown/LaTeX 表格
    ├── figures/                # PNG/PDF 图
    ├── summary_all.csv         # 8 组实验一行汇总
    └── 案例数据.xlsx
```

## 3. 数据

`data/` 下有三张核心表：

| 文件 | 一行表示 | 关键字段 |
|---|---|---|
| `sku数据.csv` | 一种商品 | `SKU编码`、`长`、`宽`、`高`、`SKU是否可以变形` |
| `耗材数据.csv` | 一种包装 | `耗材名称`、`耗材类型`（箱/袋）、`长`、`宽`、`高`、`价格元` |
| `订单数据.csv` | 一条订单行 | `订单号`、`SKU编码`、`数量` |

规模：1,000 张订单、9,499 条订单行、113,786 件商品、30 种 SKU、29 种包装（22 种纸箱 + 7 种平袋）。

- 长度单位 mm，体积单位 mm³，价格单位元。
- 袋子的“高”记为 1 mm；求解时按 $L_{\text{box}}=A-h$、$W_{\text{box}}=B-h$、$H_{\text{box}}=h$ 转化为虚拟长方体。
- 价格为参考价格，仅用于案例对照，不代表真实采购价。
- `data/` 下是项目随附、可供参考的三张 CSV，可直接用于运行和复现实验。
- 商品、包装、企业与全部订单均为虚构；耗材名称中的“云盒优选”仅为示例前缀。

详细字段与数据说明见 [`docs/01_数据说明.md`](docs/01_数据说明.md)。

## 4. 求解器

Rust 程序读取 `data/`，按以下流程求解每一张订单：

1. 把平袋按 4 mm 步长枚举高度，转化为虚拟长方体；
2. 按参照容积升序尝试候选包装；
3. 对每个候选生成基本块、简单块和一般块；
4. 用块构造＋束搜索寻找完整布局；
5. 对布局做独立几何校验，写出坐标与汇总。

常用命令：

```bash
# 主实验：纸箱 + 袋子，3,000 ms/单
cargo run --release -- --data data --out results/full_boxes_bags \
  --threads 10 --no-deform --time-ms 3000

# 仅纸箱
cargo run --release -- --data data --out results/full_boxes \
  --threads 10 --no-deform --no-bags --time-ms 3000

# 参数对照：固定 4 轮双倍搜索
cargo run --release -- --data data --out results/param_b16 \
  --threads 10 --no-deform --rounds 4 --max-beam-width 16

# 关闭一般块
cargo run --release -- --data data --out results/param_b16_no_general \
  --threads 10 --no-deform --rounds 4 --max-beam-width 16 --no-general

# 柔性对照：启用默认的 10% 形变
cargo run --release -- --data data --out results/flex_deform \
  --threads 10 --rounds 4 --max-beam-width 16
```

参数含义：

| 参数 | 默认 | 说明 |
|---|---:|---|
| `--time-ms` | 3000 | 单订单主搜索软预算 |
| `--rounds` | 未设置 | 固定双倍搜索轮数；设置后忽略墙钟 |
| `--max-beam-width` | 16 | 束宽上限 |
| `--max-bl` | 10000 | 块库上限 |
| `--min-fr` | 0.98 | 块内最低体积利用率 |
| `--alpha/--beta/--gamma` | 4/1/0.2 | 块评分权重 |
| `--no-bags` | 关（默认含袋） | 只保留纸箱 |
| `--no-deform` | 关（默认启用 10% 形变） | 商品按刚性处理 |
| `--no-general` | 关（默认含一般块） | 关闭一般块 |
| `--orders` | 全部 | 只处理前 N 单，便于冒烟测试 |

## 5. 结果与输出

每次运行在 `results/<run>/` 下生成：

| 文件 | 内容 |
|---|---|
| `solution.csv` | 逐件坐标：订单号、包裹号、耗材名称、SKU、起止坐标 |
| `summary.csv` | 逐单：耗材、类型、价格、箱型、体积、装载率、上界、块统计、耗时、回退标记 |
| `run_report.txt` | 汇总：完成数、平均装载率、上界、差距、墙钟、费用、校验错误数 |
| `verification_errors.txt` | 内部校验结果（正常为 `OK: no violations`） |

`outputs/` 下生成：

- `tables/case_results.md/.tex`：两组批量结果；
- `tables/param_results.md/.tex`：五组参数对照；
- `tables/flex_compare.md/.tex`：刚性与 10% 形变对照；
- `tables/data_summary.md/.tex`：数据规模；
- `tables/six_item.md/.tex`：六件手工证书；
- `tables/order0.md/.tex`：订单 0 的选箱结果；
- `figures/*.png/.pdf`：装载率分布、实际值—上界散点、参数对照、包装结构；
- `summary_all.csv`：8 组实验一行汇总；
- `案例数据.xlsx`：数据表与运行汇总。

`solution.csv` 体积较大（每组约数 MB），默认不纳入版本控制；运行 `tools/run_all.sh` 会重新生成。`summary.csv`、`run_report.txt` 与 `outputs/` 会随仓库保留，方便不重跑也能看结果。

## 6. 复现性说明

- **数据**：使用项目随附的三张 CSV，不依赖重新生成。
- **固定轮数实验**（`--rounds 4`）：确定性强，坐标文件可逐字节复现。
- **3,000 ms 实验**：主搜索按墙钟停止，受机器速度和负载影响；不同机器、不同次运行的逐单耗时会变，因此只保证量级和统计结论，不保证逐位一致。
- **袋型转化**：4 mm 步长加“最大容积高度”一个补充候选；主实验使用 `--no-deform`，柔性对照单独启用默认的 10% 形变。
- **校验**：Rust 内部校验与 `tools/verify_results.py` 是两套独立实现；后者会重新读取原始 CSV、重算虚拟三边、装载率、上界和费用。

## 7. 文档

- [数据说明](docs/01_数据说明.md)
- [算法说明](docs/02_算法说明.md)
- [实验与结果](docs/03_实验与结果.md)

## 8. 适用范围

本实现用于教学与算法对照：只检查几何边界、刚性/10% 形变、单订单单包裹和包装目录选择；不检查支撑、承重、缓冲、封口工艺、库存共享和拆单。把这些条件加入模型后，目标、可行域和算法都需要重新检查。
