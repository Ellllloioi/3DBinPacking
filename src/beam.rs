//! Block-based beam search with the double-effort mechanism.

use crate::block::{BlockGenParams, BlockSet};
use crate::container::ContainerSpec;
use crate::eval::{block_evaluation, build_knapsack_tables, current_utilization, EvalParams};
use crate::geometry::{Aabb, AabbTree};
use crate::model::Instance;
use crate::state::{PlacedBlock, State};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct SearchParams {
    pub block_gen: BlockGenParams,
    pub eval: EvalParams,
    /// Per-container wall-clock limit in milliseconds (default: 3000 ms).
    pub time_limit_ms: u64,
    /// Optional deterministic override: run exactly this many double-effort
    /// rounds and ignore the wall clock.
    pub rounds_limit: Option<usize>,
    /// Upper bound on the beam width actually materialised.
    pub max_beam_width: usize,
    /// Whether bag-converted containers participate in box selection.
    pub enable_bags: bool,
    /// Print a progress line per finished order (thread-safe enough for logs).
    pub progress: bool,
}

impl Default for SearchParams {
    fn default() -> Self {
        Self {
            block_gen: BlockGenParams::default(),
            eval: EvalParams::default(),
            time_limit_ms: 3_000,
            rounds_limit: None,
            max_beam_width: 16,
            enable_bags: true,
            progress: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PackSolution {
    pub container: ContainerSpec,
    pub placed: Vec<PlacedBlock>,
    pub placed_volume: i64,
    pub load_ratio: f64,
    pub rounds: usize,
}

#[derive(Clone, Debug)]
pub struct SearchStats {
    pub beam_rounds: usize,
    pub layers: usize,
    pub expanded_states: usize,
    pub greedy_calls: usize,
    pub block_count: usize,
    pub basic_count: usize,
    pub simple_count: usize,
    pub general_count: usize,
    pub blocks_truncated: bool,
    pub timed_out: bool,
}

struct GreedyOutcome {
    state: State,
    score: f64,
    complete: bool,
}

fn now_expired(deadline: Option<Instant>) -> bool {
    matches!(deadline, Some(d) if Instant::now() >= d)
}

/// Expand one state into at most `width` successors.
fn expand(
    state: &State,
    width: usize,
    container: &Aabb,
    instance: &Instance,
    params: &SearchParams,
    deadline: Option<Instant>,
) -> Vec<State> {
    if state.remaining_empty() || width == 0 || now_expired(deadline) {
        return Vec::new();
    }
    let Some(space_idx) = state.select_space(container) else {
        return Vec::new();
    };
    let space = state.spaces[space_idx];
    let tables = build_knapsack_tables(
        &space,
        &state.remaining,
        instance,
        params.block_gen.max_deform,
        params.block_gen.enable_deform,
    );
    let (corner, _) = State::anchor_corner(&space, container);
    let placed_tree = AabbTree::build(state.placed.iter().enumerate().map(|(i, p)| (i, p.aabb())));

    let mut scored: Vec<(f64, usize)> = Vec::with_capacity(state.blocks.len());
    for (i, b) in state.blocks.iter().enumerate() {
        if !State::fits_block(&space, b) {
            continue;
        }
        let p1 = State::anchor_position(&space, b.size, corner);
        let s = block_evaluation(
            b,
            &space,
            p1,
            state,
            container,
            &placed_tree,
            &tables,
            &params.eval,
        );
        scored.push((s, i));
    }
    // Highest evaluation first; deterministic block-id tie-break.
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| state.blocks[a.1].id.cmp(&state.blocks[b.1].id))
    });
    let take = width.min(scored.len());
    let mut out = Vec::with_capacity(take);
    for &(_, i) in &scored[..take] {
        if now_expired(deadline) {
            break;
        }
        let block = state.blocks[i].clone();
        if let Some(next) = state.place(
            block,
            space_idx,
            container,
            instance,
            params.block_gen.max_deform,
            params.block_gen.enable_deform,
        ) {
            out.push(next);
        }
    }
    out
}

/// Greedy completion used to score a state node.
fn greedy(
    start: &State,
    container: &Aabb,
    container_max_volume: i64,
    instance: &Instance,
    params: &SearchParams,
    deadline: Option<Instant>,
) -> GreedyOutcome {
    let mut state = start.clone();
    let max_steps = state.remaining.iter().map(|&n| n as usize).sum::<usize>() + 1;
    let mut steps = 0usize;
    while steps < max_steps {
        if state.remaining_empty() || now_expired(deadline) {
            break;
        }
        let Some(space_idx) = state.select_space(container) else {
            break;
        };
        let space = state.spaces[space_idx];
        let tables = build_knapsack_tables(
            &space,
            &state.remaining,
            instance,
            params.block_gen.max_deform,
            params.block_gen.enable_deform,
        );
        let (corner, _) = State::anchor_corner(&space, container);
        let placed_tree =
            AabbTree::build(state.placed.iter().enumerate().map(|(i, p)| (i, p.aabb())));

        let mut best: Option<(f64, usize)> = None;
        for (i, b) in state.blocks.iter().enumerate() {
            if !State::fits_block(&space, b) {
                continue;
            }
            let p1 = State::anchor_position(&space, b.size, corner);
            let s = block_evaluation(
                b,
                &space,
                p1,
                &state,
                container,
                &placed_tree,
                &tables,
                &params.eval,
            );
            let better = match best {
                None => true,
                Some((bs, bi)) => s > bs || (s == bs && b.id < state.blocks[bi].id),
            };
            if better {
                best = Some((s, i));
            }
        }
        let Some((_, bi)) = best else {
            break;
        };
        let block = state.blocks[bi].clone();
        match state.place(
            block,
            space_idx,
            container,
            instance,
            params.block_gen.max_deform,
            params.block_gen.enable_deform,
        ) {
            Some(next) => state = next,
            None => break, // short-circuit fired
        }
        steps += 1;
        if now_expired(deadline) {
            break;
        }
    }
    let complete = state.remaining_empty();
    let score = current_utilization(&state, container_max_volume);
    GreedyOutcome {
        state,
        score,
        complete,
    }
}

/// One call of one beam-search round.
fn beam_round(
    root: &State,
    container_spec: &ContainerSpec,
    instance: &Instance,
    params: &SearchParams,
    width: f64,
    best: &mut Option<PackSolution>,
    stats: &mut SearchStats,
    deadline: Option<Instant>,
) {
    let container = Aabb::new(
        [0, 0, 0],
        [container_spec.l, container_spec.w, container_spec.h],
    );
    let container = &container;
    let container_max_volume = container_spec.max_volume;
    let w = (width.ceil().max(1.0) as usize).min(params.max_beam_width);
    let mut layer: Vec<State> = vec![root.clone()];
    let mut first = true;
    stats.beam_rounds += 1;

    while !layer.is_empty() && !now_expired(deadline) {
        stats.layers += 1;
        let mut next_layer: Vec<State> = Vec::new();
        for s in &layer {
            let expand_width = if first { w.saturating_mul(w) } else { w };
            let succ = expand(s, expand_width, container, instance, params, deadline);
            stats.expanded_states += 1 + succ.len();
            next_layer.extend(succ);
        }
        first = false;
        if next_layer.is_empty() {
            break;
        }

        // Evaluate every successor with the greedy completion.
        struct Scored {
            state: State,
            greedy_score: f64,
            current_util: f64,
            remaining: Vec<u32>,
        }
        let mut scored: Vec<Scored> = Vec::with_capacity(next_layer.len());
        for s in next_layer {
            if now_expired(deadline) {
                break;
            }
            let state_util = current_utilization(&s, container_max_volume);
            let g = greedy(
                &s,
                container,
                container_max_volume,
                instance,
                params,
                deadline,
            );
            stats.greedy_calls += 1;
            if g.complete {
                let vol = g.state.placed_volume();
                let ratio = vol as f64 / container_max_volume.max(1) as f64;
                let better = best.as_ref().map(|b| ratio > b.load_ratio).unwrap_or(true);
                if better {
                    *best = Some(PackSolution {
                        container: container_spec.clone(),
                        placed: g.state.placed.clone(),
                        placed_volume: vol,
                        load_ratio: ratio,
                        rounds: stats.beam_rounds,
                    });
                }
            }
            scored.push(Scored {
                state: s,
                greedy_score: g.score,
                current_util: state_util,
                remaining: g.state.remaining.clone(),
            });
        }
        if scored.is_empty() {
            break;
        }

        // State pruning: states whose greedy completions contain the same set
        // of items are similar; keep the one with the smallest CURRENT space
        // utilization.
        let mut keep_map: HashMap<Vec<u32>, usize> = HashMap::new();
        let mut kept: Vec<usize> = Vec::new();
        for (i, s) in scored.iter().enumerate() {
            match keep_map.get(&s.remaining) {
                None => {
                    keep_map.insert(s.remaining.clone(), i);
                    kept.push(i);
                }
                Some(&j) => {
                    if s.current_util < scored[j].current_util {
                        // Replace j with i.
                        keep_map.insert(s.remaining.clone(), i);
                        if let Some(pos) = kept.iter().position(|&x| x == j) {
                            kept[pos] = i;
                        }
                    }
                }
            }
        }

        // Keep the best `w` by greedy score.
        kept.sort_by(|&a, &b| {
            scored[b]
                .greedy_score
                .partial_cmp(&scored[a].greedy_score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| scored[a].state.tie_key().cmp(&scored[b].state.tie_key()))
        });
        kept.truncate(w);
        layer = kept.into_iter().map(|i| scored[i].state.clone()).collect();
    }
}

/// double-effort loop around the beam search.
pub fn solve_container(
    container: &ContainerSpec,
    counts: &[u32],
    blocks: &BlockSet,
    instance: &Instance,
    params: &SearchParams,
) -> (Option<PackSolution>, SearchStats) {
    let container_aabb = Aabb::new([0, 0, 0], [container.l, container.w, container.h]);
    let root = State::initial(vec![container_aabb], counts, blocks.blocks.clone());
    let mut best: Option<PackSolution> = None;
    let mut stats = SearchStats {
        beam_rounds: 0,
        layers: 0,
        expanded_states: 0,
        greedy_calls: 0,
        block_count: blocks.len(),
        basic_count: blocks.basic_count,
        simple_count: blocks.simple_count,
        general_count: blocks.general_count,
        blocks_truncated: blocks.truncated,
        timed_out: false,
    };

    let deadline = if params.rounds_limit.is_some() || params.time_limit_ms == 0 {
        None
    } else {
        Some(Instant::now() + std::time::Duration::from_millis(params.time_limit_ms))
    };

    let mut w = 1.0f64;
    let mut rounds = 0usize;
    let mut capped = false;
    loop {
        if now_expired(deadline) {
            stats.timed_out = true;
            break;
        }
        beam_round(
            &root, container, instance, params, w, &mut best, &mut stats, deadline,
        );
        rounds += 1;
        if let Some(limit) = params.rounds_limit {
            if rounds >= limit {
                break;
            }
        }
        if capped {
            break;
        }
        if now_expired(deadline) {
            stats.timed_out = true;
            break;
        }
        // Double effort: w <- sqrt(2) * w.
        w *= std::f64::consts::SQRT_2;
        if w.ceil() as usize > params.max_beam_width {
            // Avoid an unbounded memory footprint; run one final round at the
            // cap and stop (further rounds would be identical).
            w = params.max_beam_width as f64;
            capped = true;
        }
        if rounds > 100_000 {
            break;
        }
    }

    if let Some(mut sol) = best {
        sol.container = container.clone();
        sol.rounds = rounds;
        (Some(sol), stats)
    } else {
        (None, stats)
    }
}

/// Exposed for the fallback solver in `packer`: a single greedy construction.
pub fn greedy_only(
    container: &ContainerSpec,
    counts: &[u32],
    blocks: &BlockSet,
    instance: &Instance,
    params: &SearchParams,
) -> Option<PackSolution> {
    let container_aabb = Aabb::new([0, 0, 0], [container.l, container.w, container.h]);
    let root = State::initial(vec![container_aabb], counts, blocks.blocks.clone());
    let g = greedy(
        &root,
        &container_aabb,
        container.max_volume,
        instance,
        params,
        None,
    );
    if g.complete {
        Some(PackSolution {
            container: container.clone(),
            placed_volume: g.state.placed_volume(),
            load_ratio: g.score,
            placed: g.state.placed,
            rounds: 0,
        })
    } else {
        None
    }
}

/// Utility for output/verification: decode all placements of a solution.
pub fn decode_solution(sol: &PackSolution) -> Vec<(usize, [i32; 3], [i32; 3], usize)> {
    let mut out = Vec::new();
    for p in &sol.placed {
        let mut items = Vec::new();
        p.block.decode([0, 0, 0], &mut items);
        for it in items {
            let p1 = [p.p1[0] + it.p1[0], p.p1[1] + it.p1[1], p.p1[2] + it.p1[2]];
            out.push((it.sku, p1, it.size, p.block.id));
        }
    }
    out
}
