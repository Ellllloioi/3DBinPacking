//! Block generation.
//!
//! Three block kinds are represented:
//!   * Basic   -- one item in one of its (possibly squeezed) orientations,
//!   * Simple  -- a regular `nx * ny * nz` repetition of one basic block,
//!   * General -- two blocks concatenated along one axis.
//!
//! A block stores its bounding box, the actual item volume it encloses, and
//! the multiset of physical SKUs it consumes.  The internal item coordinates
//! are reconstructed recursively by `decode`, so large simple blocks do not
//! allocate one placement per item in every block.

use crate::model::{Instance, Sku};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum BlockKind {
    Basic {
        sku: usize,
        /// The (possibly squeezed) item size in this orientation.
        item_size: [i32; 3],
    },
    Simple {
        basic: Arc<Block>,
        counts: [i32; 3],
    },
    General {
        a: Arc<Block>,
        b: Arc<Block>,
        axis: usize,
    },
}

#[derive(Clone, Debug)]
pub struct Block {
    pub id: usize,
    pub size: [i32; 3],
    pub actual_volume: i64,
    pub item_count: u32,
    /// Sorted `(sku, count)` multiset consumed by the block.
    pub items: Vec<(usize, u32)>,
    pub kind: BlockKind,
}

impl Block {
    /// Append all item placements (coordinates relative to the block origin).
    pub fn decode(&self, offset: [i32; 3], out: &mut Vec<ItemPlacement>) {
        match &self.kind {
            BlockKind::Basic { sku, item_size } => out.push(ItemPlacement {
                sku: *sku,
                p1: offset,
                size: *item_size,
            }),
            BlockKind::Simple { basic, counts } => {
                for ix in 0..counts[0] {
                    for iy in 0..counts[1] {
                        for iz in 0..counts[2] {
                            let off = [
                                offset[0] + ix * basic.size[0],
                                offset[1] + iy * basic.size[1],
                                offset[2] + iz * basic.size[2],
                            ];
                            basic.decode(off, out);
                        }
                    }
                }
            }
            BlockKind::General { a, b, axis } => {
                a.decode(offset, out);
                let mut off = offset;
                off[*axis] += a.size[*axis];
                b.decode(off, out);
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ItemPlacement {
    pub sku: usize,
    pub p1: [i32; 3],
    pub size: [i32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct BlockGenParams {
    /// `min_fr`: minimum internal volume utilization (default 0.98).
    pub min_fill_ratio: f64,
    /// `max_bl`: maximum number of generated blocks (default 10000).
    pub max_blocks: usize,
    /// Maximum per-dimension deformation ratio (0.10 for the case data).
    pub max_deform: f64,
    pub enable_deform: bool,
    pub enable_general: bool,
    /// Safety valve for the O(|P|*|B|) combination loop.
    pub max_general_pairs: u64,
}

impl Default for BlockGenParams {
    fn default() -> Self {
        Self {
            min_fill_ratio: 0.98,
            max_blocks: 10_000,
            max_deform: 0.10,
            enable_deform: true,
            enable_general: true,
            max_general_pairs: 20_000_000,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlockSet {
    pub blocks: Vec<Arc<Block>>,
    pub basic_count: usize,
    pub simple_count: usize,
    pub general_count: usize,
    pub truncated: bool,
}

impl BlockSet {
    pub fn len(&self) -> usize {
        self.blocks.len()
    }
}

type BlockKey = ([i32; 3], Vec<(u16, u16)>);

#[inline]
fn key_of(size: [i32; 3], items: &[(usize, u32)]) -> BlockKey {
    (
        size,
        items.iter().map(|&(s, n)| (s as u16, n as u16)).collect(),
    )
}

#[inline]
fn merge_items(a: &[(usize, u32)], b: &[(usize, u32)]) -> Vec<(usize, u32)> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            std::cmp::Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                out.push((a[i].0, a[i].1 + b[j].1));
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

#[inline]
fn feasible(items: &[(usize, u32)], counts: &[u32]) -> bool {
    items
        .iter()
        .all(|&(s, n)| counts.get(s).copied().unwrap_or(0) >= n)
}

fn unique_permutations(d: [i32; 3]) -> Vec<[i32; 3]> {
    let mut set = BTreeSet::new();
    let idx = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for p in idx {
        set.insert([d[p[0]], d[p[1]], d[p[2]]]);
    }
    set.into_iter().collect()
}

/// Generate the full block set for one concrete container.
pub fn generate_blocks(
    instance: &Instance,
    order_counts: &[u32],
    container: [i32; 3],
    params: &BlockGenParams,
) -> BlockSet {
    let mut next_id = 0usize;
    let mut basics: Vec<Arc<Block>> = Vec::new();

    // ---------- Basic blocks ----------
    for (sku_id, &qty) in order_counts.iter().enumerate() {
        if qty == 0 {
            continue;
        }
        let sku: &Sku = &instance.skus[sku_id];
        const ALL_MASKS: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
        const ORIGINAL_ONLY: [u8; 1] = [0];
        let masks: &[u8] = if params.enable_deform && sku.deformable {
            &ALL_MASKS
        } else {
            &ORIGINAL_ONLY
        };
        for &mask in masks {
            let mut dims = sku.dims();
            if mask != 0 {
                let f = 1.0 - params.max_deform;
                for (k, dim) in dims.iter_mut().enumerate() {
                    if mask & (1 << k) != 0 {
                        *dim = ((*dim as f64) * f).ceil() as i32;
                        *dim = (*dim).max(1);
                    }
                }
            }
            let mut local: Vec<Arc<Block>> = Vec::new();
            for perm in unique_permutations(dims) {
                if perm[0] > container[0] || perm[1] > container[1] || perm[2] > container[2] {
                    continue;
                }
                // Dominance filtering among blocks of the same SKU variant:
                // if an existing block is componentwise no larger, the new
                // orientation cannot add anything for this one-item block.
                let dominated = local
                    .iter()
                    .any(|b| b.size[0] <= perm[0] && b.size[1] <= perm[1] && b.size[2] <= perm[2]);
                if dominated {
                    continue;
                }
                local.retain(|b| {
                    !(perm[0] <= b.size[0] && perm[1] <= b.size[1] && perm[2] <= b.size[2])
                });
                let vol = perm[0] as i64 * perm[1] as i64 * perm[2] as i64;
                local.push(Arc::new(Block {
                    id: next_id,
                    size: perm,
                    actual_volume: vol,
                    item_count: 1,
                    items: vec![(sku_id, 1)],
                    kind: BlockKind::Basic {
                        sku: sku_id,
                        item_size: perm,
                    },
                }));
                next_id += 1;
            }
            basics.extend(local);
        }
    }

    // ---------- Simple blocks ----------
    let mut simple: Vec<Arc<Block>> = Vec::new();
    let mut simple_seen: HashSet<BlockKey> = HashSet::new();
    for basic in &basics {
        let (sku_id, per_block) = basic.items[0];
        debug_assert_eq!(per_block, 1);
        let m = (order_counts[sku_id] / per_block) as i32;
        let x_max = m.min(container[0] / basic.size[0]);
        let y_max = m.min(container[1] / basic.size[1]);
        let z_max = m.min(container[2] / basic.size[2]);
        for x in 1..=x_max {
            for y in 1..=y_max {
                for z in 1..=z_max {
                    let n = x * y * z;
                    if n > m {
                        break;
                    }
                    if n <= 1 {
                        continue;
                    }
                    let size = [x * basic.size[0], y * basic.size[1], z * basic.size[2]];
                    if size[0] > container[0] || size[1] > container[1] || size[2] > container[2] {
                        continue;
                    }
                    let items = vec![(sku_id, n as u32)];
                    let key = key_of(size, &items);
                    if !simple_seen.insert(key) {
                        continue;
                    }
                    let block = Arc::new(Block {
                        id: next_id,
                        size,
                        actual_volume: basic.actual_volume * n as i64,
                        item_count: n as u32,
                        items,
                        kind: BlockKind::Simple {
                            basic: basic.clone(),
                            counts: [x, y, z],
                        },
                    });
                    next_id += 1;
                    simple.push(block);
                }
            }
        }
    }
    let simple_count = simple.len();

    // Keep every basic block; cap the seed set with the largest simple blocks
    // when the seed alone exceeds max_bl (documented practical safeguard).
    let mut seed: Vec<Arc<Block>> = Vec::with_capacity(basics.len() + simple.len());
    seed.extend(basics.iter().cloned());
    let seed_truncated = seed.len() + simple.len() > params.max_blocks;
    if seed_truncated {
        simple.sort_by(|a, b| {
            b.actual_volume
                .cmp(&a.actual_volume)
                .then_with(|| b.item_count.cmp(&a.item_count))
                .then_with(|| a.id.cmp(&b.id))
        });
        let room = params.max_blocks.saturating_sub(seed.len());
        seed.extend(simple.into_iter().take(room));
    } else {
        seed.extend(simple);
    }

    // Different deformation masks can collapse to the same size/items key
    // (for example when a dimension is small enough that ceil(0.9*d) == d).
    // Keep the first representative so B contains no duplicates.
    let mut seed_seen: HashSet<BlockKey> = HashSet::with_capacity(seed.len());
    seed.retain(|b| seed_seen.insert(key_of(b.size, &b.items)));
    let basic_count = seed
        .iter()
        .filter(|b| matches!(&b.kind, BlockKind::Basic { .. }))
        .count();

    let mut seen: HashSet<BlockKey> = seed.iter().map(|b| key_of(b.size, &b.items)).collect();

    let mut blocks = seed.clone();
    let mut general_count = 0usize;
    let mut truncated = seed_truncated;
    let mut pairs: u64 = 0;

    // ---------- General blocks (general block generation) ----------
    if params.enable_general {
        let mut frontier: Vec<Arc<Block>> = seed;
        while blocks.len() < params.max_blocks && !frontier.is_empty() {
            let mut next: Vec<Arc<Block>> = Vec::new();
            'outer: for a in &frontier {
                for b in &blocks {
                    if pairs >= params.max_general_pairs {
                        truncated = true;
                        break 'outer;
                    }
                    pairs += 3;
                    for axis in 0..3 {
                        let mut size = a.size;
                        size[axis] = a.size[axis] + b.size[axis];
                        let i = (axis + 1) % 3;
                        let j = (axis + 2) % 3;
                        size[i] = a.size[i].max(b.size[i]);
                        size[j] = a.size[j].max(b.size[j]);
                        if size[0] > container[0]
                            || size[1] > container[1]
                            || size[2] > container[2]
                        {
                            continue;
                        }
                        let actual = a.actual_volume + b.actual_volume;
                        let bbox = size[0] as i64 * size[1] as i64 * size[2] as i64;
                        // Small epsilon so an exact min_fr boundary is accepted.
                        if (actual as f64) + 1e-9 < params.min_fill_ratio * bbox as f64 {
                            continue;
                        }
                        let items = merge_items(&a.items, &b.items);
                        if !feasible(&items, order_counts) {
                            continue;
                        }
                        let key = key_of(size, &items);
                        if !seen.insert(key) {
                            continue;
                        }
                        let block = Arc::new(Block {
                            id: next_id,
                            size,
                            actual_volume: actual,
                            item_count: a.item_count + b.item_count,
                            items,
                            kind: BlockKind::General {
                                a: a.clone(),
                                b: b.clone(),
                                axis,
                            },
                        });
                        next_id += 1;
                        next.push(block);
                        if blocks.len() + next.len() >= params.max_blocks {
                            break 'outer;
                        }
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            general_count += next.len();
            blocks.extend(next.iter().cloned());
            if blocks.len() > params.max_blocks {
                blocks.truncate(params.max_blocks);
                truncated = true;
            }
            frontier = next;
        }
    }

    BlockSet {
        blocks,
        basic_count,
        simple_count,
        general_count,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_permutations_dedup() {
        assert_eq!(unique_permutations([2, 2, 3]).len(), 3);
        assert_eq!(unique_permutations([1, 2, 3]).len(), 6);
    }

    #[test]
    fn merge_counts() {
        let a = vec![(0, 1), (2, 3)];
        let b = vec![(1, 2), (2, 1)];
        assert_eq!(merge_items(&a, &b), vec![(0, 1), (1, 2), (2, 4)]);
    }
}
