//! Result CSV output, solution verification, and run summary.

use crate::beam::decode_solution;
use crate::model::{ConsumableKind, Instance};
use crate::packer::OrderResult;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub fn write_solution_csv(path: &Path, results: &[OrderResult]) -> std::io::Result<()> {
    let f = File::create(path)?;
    let mut w = BufWriter::new(f);
    writeln!(
        w,
        "订单号,包裹号,耗材名称,SKU,xStart,yStart,zStart,xEnd,yEnd,zEnd"
    )?;
    for r in results {
        let Some(sol) = &r.solution else {
            continue;
        };
        let items = decode_solution(sol);
        for (sku, p1, size, _) in items {
            let p2 = [p1[0] + size[0], p1[1] + size[1], p1[2] + size[2]];
            writeln!(
                w,
                "{},{},{},{},{},{},{},{},{},{}",
                r.order_id, 1, sol.container.name, sku, p1[0], p1[1], p1[2], p2[0], p2[1], p2[2]
            )?;
        }
    }
    w.flush()
}

pub fn write_summary_csv(path: &Path, results: &[OrderResult]) -> std::io::Result<()> {
    let f = File::create(path)?;
    let mut w = BufWriter::new(f);
    writeln!(
        w,
        "订单号,耗材名称,类型,价格元,箱长,箱宽,箱高,最大体积,实际体积,装载体积,实际装载率,仅箱子上界,箱子袋子上界,完成,候选数,已尝试,块数,基础块,简单块,一般块,束轮次,greedy调用,耗时ms,使用贪心回退"
    )?;
    for r in results {
        let (name, kind, price, l, wh, h, maxv, actv, vol, ratio) = match &r.solution {
            Some(s) => (
                s.container.name.clone(),
                match s.container.kind {
                    ConsumableKind::Box => "箱",
                    ConsumableKind::Bag => "袋",
                },
                s.container
                    .price
                    .map(|p| format!("{p:.2}"))
                    .unwrap_or_default(),
                s.container.l,
                s.container.w,
                s.container.h,
                s.container.max_volume,
                s.container.actual_volume,
                s.placed_volume,
                s.load_ratio,
            ),
            None => (String::new(), "", String::new(), 0, 0, 0, 0, 0, 0, 0.0),
        };
        writeln!(
            w,
            "{},{},{},{},{},{},{},{},{},{},{:.8},{},{},{},{},{},{},{},{},{},{},{},{:.3},{}",
            r.order_id,
            name,
            kind,
            price,
            l,
            wh,
            h,
            maxv,
            actv,
            vol,
            ratio,
            r.upper_bound_boxes
                .map(|x| format!("{x:.8}"))
                .unwrap_or_default(),
            r.upper_bound_bags
                .map(|x| format!("{x:.8}"))
                .unwrap_or_default(),
            r.solution.is_some(),
            r.stats.candidates,
            r.stats.tried,
            r.stats.blocks,
            r.stats.basic_blocks,
            r.stats.simple_blocks,
            r.stats.general_blocks,
            r.stats.beam_rounds,
            r.stats.greedy_calls,
            r.solve_ms,
            r.stats.used_greedy_fallback
        )?;
    }
    w.flush()
}

/// Returns human-readable violations; an empty vector means the solution is
/// feasible with respect to the rigid/deformable single-parcel model.
pub fn verify(results: &[OrderResult], instance: &Instance, max_deform: f64) -> Vec<String> {
    let mut errors = Vec::new();
    for r in results {
        let Some(sol) = &r.solution else {
            errors.push(format!("order {}: no packing solution", r.order_id));
            continue;
        };
        let order = &instance.orders[r.order_id];
        let expected = instance.order_counts(order);
        let mut actual = vec![0u32; instance.skus.len()];

        let mut item_boxes: Vec<([i32; 3], [i32; 3], usize)> = Vec::new();
        let mut max_x = 0;
        let mut max_y = 0;
        let mut max_z = 0;

        for (sku, p1, size, _block_id) in decode_solution(sol) {
            actual[sku] += 1;
            let p2 = [p1[0] + size[0], p1[1] + size[1], p1[2] + size[2]];
            if p1[0] < 0 || p1[1] < 0 || p1[2] < 0 {
                errors.push(format!(
                    "order {}: item {sku} has negative coordinate",
                    r.order_id
                ));
            }
            if p2[0] > sol.container.l || p2[1] > sol.container.w || p2[2] > sol.container.h {
                errors.push(format!(
                    "order {}: item {sku} out of bounds {:?} / container {:?}",
                    r.order_id,
                    p2,
                    [sol.container.l, sol.container.w, sol.container.h]
                ));
            }
            max_x = max_x.max(p2[0]);
            max_y = max_y.max(p2[1]);
            max_z = max_z.max(p2[2]);

            let s = &instance.skus[sku];
            let mut orig = [s.l, s.w, s.h];
            let mut got = size;
            orig.sort_unstable();
            got.sort_unstable();
            if s.deformable {
                for k in 0..3 {
                    let lower = (orig[k] as f64 * (1.0 - max_deform)).floor() as i32;
                    if got[k] > orig[k] || got[k] < lower {
                        errors.push(format!(
                            "order {}: deformed item {sku} dims {:?} not within [{lower},{:?}]",
                            r.order_id, got, orig[k]
                        ));
                    }
                }
            } else if got != orig {
                errors.push(format!(
                    "order {}: rigid item {sku} dims changed {:?} -> {:?}",
                    r.order_id, orig, got
                ));
            }
            item_boxes.push((p1, p2, sku));
        }

        for sku in 0..actual.len() {
            if actual[sku] != expected[sku] {
                errors.push(format!(
                    "order {}: sku {} count {} != {}",
                    r.order_id, sku, actual[sku], expected[sku]
                ));
            }
        }

        // Pairwise overlap check.
        for i in 0..item_boxes.len() {
            for j in (i + 1)..item_boxes.len() {
                let (a1, a2, _) = item_boxes[i];
                let (b1, b2, _) = item_boxes[j];
                let overlap = a1[0] < b2[0]
                    && b1[0] < a2[0]
                    && a1[1] < b2[1]
                    && b1[1] < a2[1]
                    && a1[2] < b2[2]
                    && b1[2] < a2[2];
                if overlap {
                    errors.push(format!(
                        "order {}: items {} and {} overlap",
                        r.order_id, item_boxes[i].2, item_boxes[j].2
                    ));
                }
            }
        }

        if let Some([bl, bw, _bh]) = sol.container.bag_origin {
            // A bag of face size (A, B) converts to (A-h, B-h, h).  The
            // virtual-box boundary already implies maxX + maxZ <= A and
            // maxY + maxZ <= B; check the seam explicitly as well.
            if max_x + max_z > bl || max_y + max_z > bw {
                errors.push(format!(
                    "order {}: bag seam constraint violated (maxX+maxZ={}, maxY+maxZ={})",
                    r.order_id,
                    max_x + max_z,
                    max_y + max_z
                ));
            }
        }
        if sol.placed_volume > sol.container.actual_volume {
            errors.push(format!(
                "order {}: placed volume {} > container volume {}",
                r.order_id, sol.placed_volume, sol.container.actual_volume
            ));
        }
        if !sol.container.name.is_empty()
            && !instance
                .consumables
                .iter()
                .any(|c| c.name == sol.container.name)
        {
            errors.push(format!(
                "order {}: unknown consumable {}",
                r.order_id, sol.container.name
            ));
        }
    }
    errors
}

pub fn write_run_report(
    path: &Path,
    results: &[OrderResult],
    errors: &[String],
    params: &crate::beam::SearchParams,
    elapsed_s: f64,
) -> std::io::Result<()> {
    let n = results.len().max(1);
    let solved = results.iter().filter(|r| r.solution.is_some()).count();
    let avg_actual: f64 = results
        .iter()
        .filter_map(|r| r.solution.as_ref().map(|s| s.load_ratio))
        .sum::<f64>()
        / n as f64;
    let avg_ub_boxes: f64 = results
        .iter()
        .filter_map(|r| r.upper_bound_boxes)
        .sum::<f64>()
        / n as f64;
    let avg_ub_bags: f64 = results
        .iter()
        .filter_map(|r| r.upper_bound_bags)
        .sum::<f64>()
        / n as f64;
    let avg_blocks = results.iter().map(|r| r.stats.blocks as f64).sum::<f64>() / n as f64;
    let max_blocks = results.iter().map(|r| r.stats.blocks).max().unwrap_or(0);
    let avg_general = results
        .iter()
        .map(|r| r.stats.general_blocks as f64)
        .sum::<f64>()
        / n as f64;
    let avg_beams = results
        .iter()
        .map(|r| r.stats.beam_rounds as f64)
        .sum::<f64>()
        / n as f64;
    let avg_greedy = results
        .iter()
        .map(|r| r.stats.greedy_calls as f64)
        .sum::<f64>()
        / n as f64;
    let avg_ms = results.iter().map(|r| r.solve_ms).sum::<f64>() / n as f64;
    let max_ms = results.iter().map(|r| r.solve_ms).fold(0.0, f64::max);
    let fallback = results
        .iter()
        .filter(|r| r.stats.used_greedy_fallback)
        .count();
    let truncated = results.iter().filter(|r| r.stats.blocks_truncated).count();
    let mut cost_sum = 0.0f64;
    let mut missing_price = 0usize;
    for price in results
        .iter()
        .filter_map(|r| r.solution.as_ref().map(|s| s.container.price))
    {
        match price {
            Some(p) => cost_sum += p,
            None => missing_price += 1,
        }
    }

    let mut f = BufWriter::new(File::create(path)?);
    writeln!(f, "Block packing run summary")?;
    writeln!(f, "===================================================")?;
    writeln!(f, "orders                : {}", results.len())?;
    writeln!(f, "solved                : {solved}")?;
    writeln!(f, "wall clock (s)        : {elapsed_s:.3}")?;
    writeln!(f, "avg solve per order ms: {avg_ms:.1} (max {max_ms:.1})")?;
    writeln!(f, "time limit per order  : {} ms", params.time_limit_ms)?;
    writeln!(
        f,
        "beam widths           : w0=1, w*=sqrt(2), cap={}",
        params.max_beam_width
    )?;
    writeln!(
        f,
        "min_fr / max_bl       : {:.3} / {}",
        params.block_gen.min_fill_ratio, params.block_gen.max_blocks
    )?;
    writeln!(
        f,
        "eval alpha/beta/gamma : {}/{}/{}",
        params.eval.alpha, params.eval.beta, params.eval.gamma
    )?;
    writeln!(
        f,
        "deformation enabled   : {} (max {:.0}%)",
        params.block_gen.enable_deform,
        params.block_gen.max_deform * 100.0
    )?;
    writeln!(f, "bags enabled          : {}", params.enable_bags)?;
    writeln!(f, "avg upper bound boxes : {:.4}%", avg_ub_boxes * 100.0)?;
    writeln!(f, "avg upper bound +bags : {:.4}%", avg_ub_bags * 100.0)?;
    writeln!(f, "avg actual load ratio : {:.4}%", avg_actual * 100.0)?;
    let relevant_ub = if params.enable_bags {
        avg_ub_bags
    } else {
        avg_ub_boxes
    };
    writeln!(
        f,
        "gap to relevant UB    : {:.4} pp ({})",
        (relevant_ub - avg_actual) * 100.0,
        if params.enable_bags {
            "boxes+bags"
        } else {
            "boxes only"
        }
    )?;
    writeln!(
        f,
        "avg blocks            : {avg_blocks:.1} (max {max_blocks}, avg general {avg_general:.1})"
    )?;
    writeln!(f, "block-set truncated   : {truncated} orders")?;
    writeln!(f, "avg beam rounds       : {avg_beams:.1}")?;
    writeln!(f, "avg greedy evaluations: {avg_greedy:.0}")?;
    writeln!(f, "greedy fallback used  : {fallback} orders")?;
    if missing_price == 0 {
        writeln!(f, "total material cost   : {cost_sum:.2} CNY")?;
    } else {
        writeln!(
            f,
            "total material cost   : n/a ({missing_price} solved orders have no price)"
        )?;
    }
    writeln!(f, "verification errors   : {}", errors.len())?;
    if !errors.is_empty() {
        writeln!(f, "\nFirst verification errors:")?;
        for e in errors.iter().take(50) {
            writeln!(f, "  - {e}")?;
        }
    }
    f.flush()
}
