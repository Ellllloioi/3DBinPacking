//! Candidate box selection around the block-based beam search.
//!
//! For one order:
//!   1. generate all boxes and bag-converted boxes,
//!   2. sort by volume ascending,
//!   3. filter by order volume and by the largest item,
//!   4. run BS-3DBPP on each candidate in order; the first complete packing is
//!      returned.  A failed candidate is short-circuited inside the search.

use crate::beam::{greedy_only, solve_container, PackSolution, SearchParams, SearchStats};
use crate::block::{generate_blocks, BlockSet};
use crate::container::{
    convert_bags_for_order, fits_largest_item, sorted_containers, volume_upper_bound, ContainerSpec,
};
use crate::model::{ConsumableKind, Instance, Order};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct OrderStats {
    pub candidates: usize,
    pub tried: usize,
    pub block_gen_ms: f64,
    pub search_ms: f64,
    pub blocks: usize,
    pub basic_blocks: usize,
    pub simple_blocks: usize,
    pub general_blocks: usize,
    pub blocks_truncated: bool,
    pub beam_rounds: usize,
    pub greedy_calls: usize,
    pub timed_out: bool,
    pub used_greedy_fallback: bool,
}

#[derive(Clone, Debug)]
pub struct OrderResult {
    pub order_id: usize,
    pub solution: Option<PackSolution>,
    /// `None` when no available container can hold the order volume.
    pub upper_bound_boxes: Option<f64>,
    pub upper_bound_bags: Option<f64>,
    pub stats: OrderStats,
    pub solve_ms: f64,
}

fn absorb(search: &mut OrderStats, s: &SearchStats) {
    search.blocks = s.block_count;
    search.basic_blocks = s.basic_count;
    search.simple_blocks = s.simple_count;
    search.general_blocks = s.general_count;
    search.blocks_truncated = s.blocks_truncated;
    search.beam_rounds = s.beam_rounds;
    search.greedy_calls = s.greedy_calls;
    search.timed_out = s.timed_out;
}

pub fn solve_order(order: &Order, instance: &Instance, params: &SearchParams) -> OrderResult {
    let started = Instant::now();
    let counts = instance.order_counts(order);
    let effective_deform = if params.block_gen.enable_deform {
        params.block_gen.max_deform
    } else {
        0.0
    };
    let min_volume = instance.order_min_volume(order, effective_deform);
    let ub_boxes = volume_upper_bound(instance, order, false).map(|x| x.0);
    let ub_bags = volume_upper_bound(instance, order, true).map(|x| x.0);

    let containers = sorted_containers(convert_bags_for_order(instance, order, 4));
    let candidate_filter = |c: &ContainerSpec| {
        if !params.enable_bags && c.kind == ConsumableKind::Bag {
            return false;
        }
        // Volume feasibility.  The min-volume bound allows deformation to
        // unlock containers whose nominal volume is below the original order
        // volume.
        c.max_volume >= min_volume
            && c.actual_volume >= min_volume
            && fits_largest_item(c, instance, order, effective_deform)
    };
    let candidates: Vec<ContainerSpec> = containers
        .into_iter()
        .filter(|c| candidate_filter(c))
        .collect();

    let mut stats = OrderStats {
        candidates: candidates.len(),
        ..Default::default()
    };
    let mut cache: HashMap<[i32; 3], BlockSet> = HashMap::new();
    let deadline = if params.rounds_limit.is_some() || params.time_limit_ms == 0 {
        None
    } else {
        Some(started + std::time::Duration::from_millis(params.time_limit_ms))
    };

    let mut solution: Option<PackSolution> = None;
    for c in &candidates {
        stats.tried += 1;
        let key = c.dims();
        let block_start = Instant::now();
        let blocks = cache
            .entry(key)
            .or_insert_with(|| generate_blocks(instance, &counts, key, &params.block_gen));
        stats.block_gen_ms += block_start.elapsed().as_secs_f64() * 1000.0;

        let now = Instant::now();
        let remain_ms = match deadline {
            None => params.time_limit_ms,
            Some(d) => {
                if now >= d {
                    0
                } else {
                    (d - now).as_millis() as u64
                }
            }
        };
        if deadline.is_some() && remain_ms == 0 {
            break;
        }
        let mut local = *params;
        local.time_limit_ms = remain_ms;
        local.rounds_limit = params.rounds_limit;

        let search_start = Instant::now();
        let (sol, sstats) = solve_container(c, &counts, blocks, instance, &local);
        stats.search_ms += search_start.elapsed().as_secs_f64() * 1000.0;
        absorb(&mut stats, &sstats);
        if sol.is_some() {
            solution = sol;
            break;
        }
        if deadline.is_some() && Instant::now() >= deadline.expect("checked") {
            break;
        }
    }

    // Deterministic fallback: if the time budget was exhausted before a
    // complete solution was found, run the plain greedy constructor (the
    // w=1 degeneration of BS-3DBPP) on the remaining candidates.  This keeps
    // the "every order gets a scheme" property required by the experiments.
    if solution.is_none() {
        stats.used_greedy_fallback = true;
        for c in &candidates {
            let key = c.dims();
            let blocks = cache
                .entry(key)
                .or_insert_with(|| generate_blocks(instance, &counts, key, &params.block_gen));
            if let Some(sol) = greedy_only(c, &counts, blocks, instance, params) {
                solution = Some(sol);
                break;
            }
        }
    }

    let solve_ms = started.elapsed().as_secs_f64() * 1000.0;
    if params.progress {
        let ratio = solution
            .as_ref()
            .map(|s| s.load_ratio * 100.0)
            .unwrap_or(f64::NAN);
        eprintln!(
            "progress order {:4} solved={} ratio={:.3}% time={:.0}ms candidates={} tried={} blocks={} fallback={}",
            order.id,
            solution.is_some(),
            ratio,
            solve_ms,
            stats.candidates,
            stats.tried,
            stats.blocks,
            stats.used_greedy_fallback
        );
    }
    OrderResult {
        order_id: order.id,
        solution,
        upper_bound_boxes: ub_boxes,
        upper_bound_bags: ub_bags,
        stats,
        solve_ms,
    }
}
