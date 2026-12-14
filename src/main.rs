//! Block-based beam-search solver for the single-order packing case.
//!
//! Usage examples:
//!   cargo run --release -- --orders 20 --time-ms 1000
//!   cargo run --release -- --time-ms 3000            # all orders
//!   cargo run --release -- --no-bags --no-deform     # boxes-only ablation
//!   cargo run --release -- --rounds 3 --orders 5     # deterministic test

mod beam;
mod block;
mod container;
mod eval;
mod geometry;
mod model;
mod output;
mod packer;
mod state;

use beam::SearchParams;
use model::Instance;
use packer::solve_order;
use rayon::prelude::*;
use std::path::PathBuf;
use std::time::Instant;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn usage() {
    eprintln!(
        "bs3dbpp -- block-based beam-search packing solver\n\
         \n\
         Options:\n\
           --data DIR           data directory (default: data)\n\
           --out DIR            output directory (default: results)\n\
           --orders N           process only the first N orders\n\
           --time-ms MS         per-order time budget (default: 3000)\n\
           --rounds N           deterministic: exactly N double-effort rounds\n\
           --max-bl N           maximum generated blocks (default: 10000)\n\
           --min-fr F           min block fill ratio (default: 0.98)\n\
           --alpha F            block-eval contact weight (default: 4.0)\n\
           --beta F             block-eval waste weight (default: 1.0)\n\
           --gamma F            block-eval item-count weight (default: 0.2)\n\
           --max-deform F       max per-dimension deformation (default: 0.10)\n\
           --max-beam-width N   beam width cap (default: 16)\n\
           --no-bags            boxes only\n\
           --no-deform          rigid items only\n\
           --no-general         disable general blocks (ablation)\n\
           --threads N          rayon worker threads\n\
           --progress           print one line per finished order to stderr\n"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if has_flag(&args, "--help") || has_flag(&args, "-h") {
        usage();
        return;
    }

    let data_dir = arg_value(&args, "--data").unwrap_or_else(|| "data".to_string());
    let out_dir = arg_value(&args, "--out").unwrap_or_else(|| "results".to_string());
    let time_ms: u64 = arg_value(&args, "--time-ms")
        .and_then(|s| s.parse().ok())
        .unwrap_or(3_000);
    let rounds_limit: Option<usize> = arg_value(&args, "--rounds").and_then(|s| s.parse().ok());
    let max_blocks: usize = arg_value(&args, "--max-bl")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10_000);
    let min_fr: f64 = arg_value(&args, "--min-fr")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.98);
    let alpha: f64 = arg_value(&args, "--alpha")
        .and_then(|s| s.parse().ok())
        .unwrap_or(4.0);
    let beta: f64 = arg_value(&args, "--beta")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    let gamma: f64 = arg_value(&args, "--gamma")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.2);
    let max_deform: f64 = arg_value(&args, "--max-deform")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.10);
    let max_beam_width: usize = arg_value(&args, "--max-beam-width")
        .and_then(|s| s.parse().ok())
        .unwrap_or(16);
    let enable_bags = !has_flag(&args, "--no-bags");
    let enable_deform = !has_flag(&args, "--no-deform");
    let enable_general = !has_flag(&args, "--no-general");
    let limit: Option<usize> = arg_value(&args, "--orders").and_then(|s| s.parse().ok());
    let threads: Option<usize> = arg_value(&args, "--threads").and_then(|s| s.parse().ok());

    let params = SearchParams {
        block_gen: block::BlockGenParams {
            min_fill_ratio: min_fr,
            max_blocks,
            max_deform,
            enable_deform,
            enable_general,
            ..Default::default()
        },
        eval: eval::EvalParams { alpha, beta, gamma },
        time_limit_ms: if rounds_limit.is_some() { 0 } else { time_ms },
        // With no time limit and no round limit the double-effort loop would
        // never terminate; default to one deterministic round in that case.
        rounds_limit: if rounds_limit.is_none() && time_ms == 0 {
            Some(1)
        } else {
            rounds_limit
        },
        max_beam_width,
        enable_bags,
        progress: has_flag(&args, "--progress"),
    };
    let instance = match Instance::load(std::path::Path::new(data_dir.as_str())) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("failed to load instance from {data_dir}: {e}");
            std::process::exit(2);
        }
    };
    let n_orders = limit
        .unwrap_or(instance.orders.len())
        .min(instance.orders.len());
    let orders = &instance.orders[..n_orders];

    let started = Instant::now();
    let results: Vec<packer::OrderResult> = if let Some(t) = threads {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(t.max(1))
            .build()
            .expect("rayon pool");
        pool.install(|| {
            orders
                .par_iter()
                .map(|o| solve_order(o, &instance, &params))
                .collect::<Vec<_>>()
        })
    } else {
        orders
            .par_iter()
            .map(|o| solve_order(o, &instance, &params))
            .collect::<Vec<_>>()
    };
    let elapsed = started.elapsed().as_secs_f64();

    let out = PathBuf::from(out_dir.as_str());
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("cannot create {}: {e}", out.display());
        std::process::exit(2);
    }
    let errors = output::verify(&results, &instance, max_deform);
    let _ = output::write_solution_csv(&out.join("solution.csv"), &results);
    let _ = output::write_summary_csv(&out.join("summary.csv"), &results);
    let _ = output::write_run_report(
        &out.join("run_report.txt"),
        &results,
        &errors,
        &params,
        elapsed,
    );
    let _ = std::fs::write(
        out.join("verification_errors.txt"),
        if errors.is_empty() {
            "OK: no violations\n".to_string()
        } else {
            errors.join("\n") + "\n"
        },
    );

    let solved = results.iter().filter(|r| r.solution.is_some()).count();
    let avg_actual: f64 = results
        .iter()
        .filter_map(|r| r.solution.as_ref().map(|s| s.load_ratio))
        .sum::<f64>()
        / results.len().max(1) as f64;
    let avg_ub_boxes: f64 = results
        .iter()
        .filter_map(|r| r.upper_bound_boxes)
        .sum::<f64>()
        / results.len().max(1) as f64;
    let avg_ub_bags: f64 = results
        .iter()
        .filter_map(|r| r.upper_bound_bags)
        .sum::<f64>()
        / results.len().max(1) as f64;
    let avg_ub = if enable_bags {
        avg_ub_bags
    } else {
        avg_ub_boxes
    };
    println!("orders: {}, solved: {}", results.len(), solved);
    println!("avg actual load ratio: {:.4}%", avg_actual * 100.0);
    println!(
        "avg upper bound ({}): {:.4}%",
        if enable_bags {
            "boxes+bags"
        } else {
            "boxes only"
        },
        avg_ub * 100.0
    );
    println!("wall clock: {:.3}s", elapsed);
    println!("verification errors: {}", errors.len());
    println!("outputs written to {}", out.display());
    if solved < results.len() {
        eprintln!(
            "warning: {} orders have no packing solution",
            results.len() - solved
        );
    }
    if !errors.is_empty() {
        std::process::exit(1);
    }
}
