//! Block evaluation:
//!
//!   BlockEvaluation(b, r) = V(b) * CS(b)^alpha * (1 - L(b,r))^beta * N(b)^(-gamma)
//!
//! `CS` is the normalized contact area.  `L` is the estimated wasted-space
//! ratio of the residual space, where the maximum usable length on each axis
//! is a subset-sum (1-D knapsack) over the remaining item dimensions.
//!
//! Subset-sum is used because value == weight in this 1-D knapsack; it is
//! computed with a bitset, which is exact and substantially faster than the
//! O(capacity) DP while preserving the same `lmax/wmax/hmax` values.

use crate::block::Block;
use crate::geometry::{Aabb, AabbTree};
use crate::model::Instance;
use crate::state::{PlacedBlock, State};

#[derive(Clone, Copy, Debug)]
pub struct EvalParams {
    pub alpha: f64,
    pub beta: f64,
    pub gamma: f64,
}

impl Default for EvalParams {
    fn default() -> Self {
        // Thesis default parameters.
        Self {
            alpha: 4.0,
            beta: 1.0,
            gamma: 0.2,
        }
    }
}

/// One subset-sum table per axis for one residual space.
#[derive(Clone, Debug, Default)]
pub struct KnapsackTables {
    pub tables: [Vec<i32>; 3],
}

impl KnapsackTables {
    #[inline]
    pub fn max_fill(&self, axis: usize, capacity: i32) -> i32 {
        if capacity < 0 {
            return 0;
        }
        let cap = capacity as usize;
        let t = &self.tables[axis];
        if t.is_empty() {
            0
        } else {
            t[cap.min(t.len() - 1)]
        }
    }
}

fn shift_or(bits: &mut [u64], w: usize, cap_bits: usize) {
    let words = bits.len();
    let word = w / 64;
    let sh = w % 64;
    if word >= words {
        return;
    }
    if sh == 0 {
        for i in (word..words).rev() {
            bits[i] |= bits[i - word];
        }
    } else {
        for i in (word..words).rev() {
            let mut v = bits[i - word] << sh;
            if i > word {
                v |= bits[i - word - 1] >> (64 - sh);
            }
            bits[i] |= v;
        }
    }
    // Mask bits beyond the capacity.
    let last_bits = cap_bits % 64;
    if last_bits != 0 {
        let mask = (1u64 << last_bits) - 1;
        if let Some(last) = bits.last_mut() {
            *last &= mask;
        }
    }
}

fn subset_sum_table(capacity: i32, weights: impl Iterator<Item = i32>) -> Vec<i32> {
    if capacity <= 0 {
        return vec![0; (capacity.max(0) + 1) as usize];
    }
    let cap = capacity as usize;
    let words = cap / 64 + 1;
    let cap_bits = cap + 1;
    let mut bits = vec![0u64; words];
    bits[0] = 1; // sum 0 is reachable
    for w in weights {
        if w <= 0 || w > capacity {
            continue;
        }
        shift_or(&mut bits, w as usize, cap_bits);
    }
    let mut table = vec![0i32; cap + 1];
    let mut last = 0i32;
    for c in 0..=cap {
        if bits[c / 64] & (1u64 << (c % 64)) != 0 {
            last = c as i32;
        }
        table[c] = last;
    }
    table
}

/// Build the three subset-sum tables for one residual space and the current
/// remaining items.  For a deformable SKU we use its most-squeezed dimension in
/// the estimate (the most permissive case).
pub fn build_knapsack_tables(
    space: &Aabb,
    remaining: &[u32],
    instance: &Instance,
    max_deform: f64,
    enable_deform: bool,
) -> KnapsackTables {
    let cap = space.size();
    let mut tables: [Vec<i32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for axis in 0..3 {
        let weights = remaining.iter().enumerate().flat_map(|(sku, &n)| {
            let s = &instance.skus[sku];
            let mut d = s.dims()[axis];
            if enable_deform && s.deformable {
                d = ((d as f64) * (1.0 - max_deform)).ceil() as i32;
            }
            std::iter::repeat(d.max(1)).take(n as usize)
        });
        tables[axis] = subset_sum_table(cap[axis], weights);
    }
    KnapsackTables { tables }
}

#[inline]
fn overlap_len(a1: i32, a2: i32, b1: i32, b2: i32) -> i32 {
    (a2.min(b2) - a1.max(b1)).max(0)
}

/// Contact area between block `b` and its neighbour `b'`.
pub fn surface_contact(size: [i32; 3], p1: [i32; 3], other: &Aabb) -> i64 {
    let p2 = [p1[0] + size[0], p1[1] + size[1], p1[2] + size[2]];
    let mut cs = 0i64;
    for k in 0..3 {
        let i = (k + 1) % 3;
        let j = (k + 2) % 3;
        let touching = p2[k] == other.min[k] || p1[k] == other.max[k];
        if !touching {
            continue;
        }
        let oi = overlap_len(p1[i], p2[i], other.min[i], other.max[i]);
        let oj = overlap_len(p1[j], p2[j], other.min[j], other.max[j]);
        if oi > 0 && oj > 0 {
            cs += oi as i64 * oj as i64;
        }
    }
    cs
}

/// Contact area with the six inner container faces.
pub fn surface_contact_with_container(size: [i32; 3], p1: [i32; 3], container: &Aabb) -> i64 {
    let p2 = [p1[0] + size[0], p1[1] + size[1], p1[2] + size[2]];
    let mut cs = 0i64;
    if p1[0] == container.min[0] {
        cs += size[1] as i64 * size[2] as i64;
    }
    if p2[0] == container.max[0] {
        cs += size[1] as i64 * size[2] as i64;
    }
    if p1[1] == container.min[1] {
        cs += size[0] as i64 * size[2] as i64;
    }
    if p2[1] == container.max[1] {
        cs += size[0] as i64 * size[2] as i64;
    }
    if p1[2] == container.min[2] {
        cs += size[0] as i64 * size[1] as i64;
    }
    if p2[2] == container.max[2] {
        cs += size[0] as i64 * size[1] as i64;
    }
    cs
}

/// Normalized contact area `CS(b)`.
///
/// The placed-block AABB tree plays the role of `get_adjacent_blocks(b, s)`
/// Query a box inflated by one unit so that face-touching
/// neighbours are returned, then compute the exact contact area.
pub fn contact_ratio(
    block: &Block,
    p1: [i32; 3],
    container: &Aabb,
    placed: &[PlacedBlock],
    placed_tree: &AabbTree,
) -> f64 {
    let mut cs = surface_contact_with_container(block.size, p1, container);
    let p2 = [
        p1[0] + block.size[0],
        p1[1] + block.size[1],
        p1[2] + block.size[2],
    ];
    let query = Aabb::new(
        [p1[0] - 1, p1[1] - 1, p1[2] - 1],
        [p2[0] + 1, p2[1] + 1, p2[2] + 1],
    );
    for id in placed_tree.query(&query) {
        if let Some(p) = placed.get(id) {
            cs += surface_contact(block.size, p1, &p.aabb());
        }
    }
    let surface = (2
        * (block.size[0] as i64 * block.size[1] as i64
            + block.size[0] as i64 * block.size[2] as i64
            + block.size[1] as i64 * block.size[2] as i64))
        .max(1);
    (cs as f64 / surface as f64).clamp(0.0, 1.0)
}

/// `L(b, r) = Vloss(b, r) / V(r)` in [0, 1].
pub fn waste_ratio(block: &Block, space: &Aabb, tables: &KnapsackTables) -> f64 {
    let ss = space.size();
    let vr = space.volume();
    if vr <= 0 {
        return 1.0;
    }
    let mut filled = 1i64;
    for axis in 0..3 {
        let cap = ss[axis] - block.size[axis];
        if cap < 0 {
            return 1.0;
        }
        let lmax = tables.max_fill(axis, cap) as i64;
        filled *= block.size[axis] as i64 + lmax;
    }
    let vloss = (vr - filled).clamp(0, vr);
    vloss as f64 / vr as f64
}

/// Equation (4-6).  The caller is responsible for `block` fitting `space`.
pub fn block_evaluation(
    block: &Block,
    space: &Aabb,
    p1: [i32; 3],
    state: &State,
    container: &Aabb,
    placed_tree: &AabbTree,
    tables: &KnapsackTables,
    params: &EvalParams,
) -> f64 {
    let v = block.actual_volume as f64;
    if v <= 0.0 {
        return 0.0;
    }
    let cs = contact_ratio(block, p1, container, &state.placed, placed_tree);
    if cs <= 0.0 {
        return 0.0;
    }
    let l = waste_ratio(block, space, tables);
    let n = block.item_count.max(1) as f64;
    v * cs.powf(params.alpha) * (1.0 - l).max(0.0).powf(params.beta) * n.powf(-params.gamma)
}

#[inline]
pub fn current_utilization(state: &State, container_max_volume: i64) -> f64 {
    state.placed_volume() as f64 / container_max_volume.max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subset_sum_is_exact() {
        let t = subset_sum_table(10, [3, 4, 6].into_iter());
        assert_eq!(t[10], 10); // 4 + 6
        assert_eq!(t[9], 9); // 3 + 6
        assert_eq!(t[2], 0);
    }

    #[test]
    fn contact_between_two_blocks() {
        let a = [2, 2, 2];
        let b = Aabb::new([2, 0, 0], [4, 2, 2]);
        assert_eq!(surface_contact(a, [0, 0, 0], &b), 4);
    }
}
