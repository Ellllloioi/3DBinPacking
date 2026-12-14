#!/usr/bin/env bash
# Full pipeline: solve -> verify -> tables -> figures -> Excel.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
cd "$HERE"
THREADS="${THREADS:-10}"
BIN="target/release/bs3dbpp"

echo "== 1/6 build =="
cargo test --locked
cargo build --locked --release

echo "== 2/6 solve (10 threads) =="
mkdir -p results
"$BIN" --data data --out results/full_boxes \
  --threads "$THREADS" --no-deform --no-bags --time-ms 3000
"$BIN" --data data --out results/full_boxes_bags \
  --threads "$THREADS" --no-deform --time-ms 3000
"$BIN" --data data --out results/param_b1 \
  --threads "$THREADS" --no-deform --rounds 4 --max-beam-width 1
"$BIN" --data data --out results/param_b4 \
  --threads "$THREADS" --no-deform --rounds 4 --max-beam-width 4
"$BIN" --data data --out results/param_b16 \
  --threads "$THREADS" --no-deform --rounds 4 --max-beam-width 16
"$BIN" --data data --out results/param_b16_no_general \
  --threads "$THREADS" --no-deform --rounds 4 --max-beam-width 16 --no-general
"$BIN" --data data --out results/param_b16_no_bags \
  --threads "$THREADS" --no-deform --rounds 4 --max-beam-width 16 --no-bags
"$BIN" --data data --out results/flex_deform \
  --threads "$THREADS" --rounds 4 --max-beam-width 16

echo "== 3/6 verify =="
python3 tools/verify_results.py --data data \
  --results results/full_boxes results/full_boxes_bags \
  results/param_b1 results/param_b4 results/param_b16 \
  results/param_b16_no_general results/param_b16_no_bags
python3 tools/verify_results.py --data data --results results/flex_deform --allow-deform
python3 tools/verify_example.py

echo "== 4/6 tables =="
python3 tools/make_tables.py

echo "== 5/6 figures =="
python3 tools/make_figures.py

echo "== 6/6 Excel =="
python3 tools/export_excel.py

echo
echo "完成。结果目录：results/，表格：outputs/tables/，图：outputs/figures/，Excel：outputs/案例数据.xlsx"
