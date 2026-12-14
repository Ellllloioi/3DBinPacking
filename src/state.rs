//! Packing state and state transition.
//!
//! State = (residual maximal spaces R, placed blocks, remaining item counts I,
//! currently feasible block set B).  A transition places a block at the anchor
//! corner of the selected residual space, splits every intersected space into
//! up to six new maximal spaces, removes contained spaces, discards blocks
//! whose item demand is no longer available, and applies the short-circuit test.

use crate::block::Block;
use crate::geometry::{Aabb, AabbTree};
use crate::model::Instance;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct PlacedBlock {
    pub block: Arc<Block>,
    pub p1: [i32; 3],
}

impl PlacedBlock {
    #[inline]
    pub fn aabb(&self) -> Aabb {
        Aabb::from_size(self.p1, self.block.size)
    }
}

#[derive(Clone, Debug)]
pub struct State {
    /// Residual maximal spaces (cover representation), possibly overlapping.
    pub spaces: Vec<Aabb>,
    pub placed: Vec<PlacedBlock>,
    /// Remaining quantity per SKU id.
    pub remaining: Vec<u32>,
    /// Blocks still feasible with respect to `remaining`.
    pub blocks: Vec<Arc<Block>>,
}

impl State {
    pub fn initial(spaces: Vec<Aabb>, counts: &[u32], blocks: Vec<Arc<Block>>) -> Self {
        Self {
            spaces,
            placed: Vec::new(),
            remaining: counts.to_vec(),
            blocks,
        }
    }

    #[inline]
    pub fn remaining_empty(&self) -> bool {
        self.remaining.iter().all(|&n| n == 0)
    }

    #[inline]
    pub fn placed_volume(&self) -> i64 {
        self.placed.iter().map(|p| p.block.actual_volume).sum()
    }

    /// Anchor corner index of `space`.  A space has eight
    /// corners, each associated with the container corner with the same
    /// low/high pattern; the anchor is the one with minimum Manhattan distance.
    /// Returns `(corner_index, distance)`.
    pub fn anchor_corner(space: &Aabb, container: &Aabb) -> (usize, i64) {
        let mut best_idx = 0usize;
        let mut best_d = i64::MAX;
        for idx in 0..8usize {
            let sp = space.corner(idx);
            let cp = container.corner(idx);
            let d = (sp[0] - cp[0]).abs() as i64
                + (sp[1] - cp[1]).abs() as i64
                + (sp[2] - cp[2]).abs() as i64;
            if d < best_d {
                best_d = d;
                best_idx = idx;
            }
        }
        (best_idx, best_d)
    }

    /// Position of the block when its anchor corner coincides with the space's
    /// anchor corner.
    pub fn anchor_position(space: &Aabb, size: [i32; 3], corner_idx: usize) -> [i32; 3] {
        let mut p = [0i32; 3];
        for k in 0..3 {
            p[k] = if corner_idx & (1 << k) != 0 {
                space.max[k] - size[k]
            } else {
                space.min[k]
            };
        }
        p
    }

    /// K3: select the residual space with the smallest anchor Manhattan
    /// distance; ties are broken by larger volume.
    pub fn select_space(&self, container: &Aabb) -> Option<usize> {
        let mut best: Option<(i64, i64, usize)> = None;
        for (i, s) in self.spaces.iter().enumerate() {
            let (_, d) = Self::anchor_corner(s, container);
            let v = s.volume();
            let better = match best {
                None => true,
                Some((bd, bv, _)) => d < bd || (d == bd && v > bv),
            };
            if better {
                best = Some((d, v, i));
            }
        }
        best.map(|(_, _, i)| i)
    }

    #[inline]
    pub fn fits_block(space: &Aabb, block: &Block) -> bool {
        let s = space.size();
        block.size[0] <= s[0] && block.size[1] <= s[1] && block.size[2] <= s[2]
    }

    /// Rotation-aware "can this item fit this space" test.  For a deformable
    /// item we use the most-squeezed dimensions (the most permissive case).
    fn item_fits_space(space: &Aabb, mut dims: [i32; 3]) -> bool {
        let mut sd = space.size();
        dims.sort_unstable();
        sd.sort_unstable();
        (0..3).all(|k| dims[k] <= sd[k])
    }

    fn item_dims_for_shortcircuit(
        instance: &Instance,
        sku: usize,
        max_deform: f64,
        enable: bool,
    ) -> [i32; 3] {
        let s = &instance.skus[sku];
        if enable && s.deformable {
            let f = 1.0 - max_deform;
            [
                ((s.l as f64) * f).ceil() as i32,
                ((s.w as f64) * f).ceil() as i32,
                ((s.h as f64) * f).ceil() as i32,
            ]
        } else {
            s.dims()
        }
    }

    /// Short-circuit test: if any remaining item cannot be
    /// put into any residual space, the current container cannot succeed.
    pub fn short_circuited(
        &self,
        instance: &Instance,
        max_deform: f64,
        enable_deform: bool,
    ) -> bool {
        for (sku, &n) in self.remaining.iter().enumerate() {
            if n == 0 {
                continue;
            }
            let dims = Self::item_dims_for_shortcircuit(instance, sku, max_deform, enable_deform);
            if !self.spaces.iter().any(|s| Self::item_fits_space(s, dims)) {
                return true;
            }
        }
        false
    }

    /// Split an intersected space into the maximal spaces left by `cut`
    /// Space splitting.
    pub fn split_space(space: &Aabb, cut: &Aabb) -> Vec<Aabb> {
        let mut out = Vec::with_capacity(6);
        for k in 0..3 {
            if space.min[k] < cut.min[k] {
                let mut hi = space.max;
                hi[k] = cut.min[k];
                let s = Aabb::new(space.min, hi);
                if !s.is_empty() {
                    out.push(s);
                }
            }
            if cut.max[k] < space.max[k] {
                let mut lo = space.min;
                lo[k] = cut.max[k];
                let s = Aabb::new(lo, space.max);
                if !s.is_empty() {
                    out.push(s);
                }
            }
        }
        out
    }

    /// Perform an action: place `block` into `spaces[space_idx]` at the anchor
    /// corner.  Returns `None` if the short-circuit test fires.
    pub fn place(
        &self,
        block: Arc<Block>,
        space_idx: usize,
        container: &Aabb,
        instance: &Instance,
        max_deform: f64,
        enable_deform: bool,
    ) -> Option<State> {
        let space = self.spaces[space_idx];
        let (corner, _) = Self::anchor_corner(&space, container);
        let p1 = Self::anchor_position(&space, block.size, corner);
        let cut = Aabb::from_size(p1, block.size);

        let mut remaining = self.remaining.clone();
        for &(sku, n) in &block.items {
            if remaining[sku] < n {
                return None;
            }
            remaining[sku] -= n;
        }

        // (1) space query: query the residual-space AABB tree for the spaces
        // overlapped by the placed cuboid; split those, keep the rest.
        let space_tree = AabbTree::build(self.spaces.iter().copied().enumerate());
        let mut overlapped = vec![false; self.spaces.len()];
        for id in space_tree.query(&cut) {
            if let Some(flag) = overlapped.get_mut(id) {
                *flag = true;
            }
        }
        let mut new_spaces: Vec<Aabb> = Vec::with_capacity(self.spaces.len() + 6);
        for (i, s) in self.spaces.iter().enumerate() {
            if overlapped[i] {
                new_spaces.extend(Self::split_space(s, &cut));
            } else {
                new_spaces.push(*s);
            }
        }
        // Remove duplicate spaces.
        new_spaces.sort_unstable();
        new_spaces.dedup();

        // (2) discard contained (non-maximal) spaces
        new_spaces.sort_by(|a, b| {
            b.volume()
                .cmp(&a.volume())
                .then_with(|| a.min.cmp(&b.min))
                .then_with(|| a.max.cmp(&b.max))
        });
        let mut maximal: Vec<Aabb> = Vec::with_capacity(new_spaces.len());
        for s in new_spaces {
            if !maximal.iter().any(|m| m.contains(&s)) {
                maximal.push(s);
            }
        }

        // (3) discard blocks whose demand cannot be met
        let blocks: Vec<Arc<Block>> = self
            .blocks
            .iter()
            .filter(|b| b.items.iter().all(|&(sku, n)| remaining[sku] >= n))
            .cloned()
            .collect();

        let mut placed = self.placed.clone();
        placed.push(PlacedBlock { block, p1 });

        let mut state = State {
            spaces: maximal,
            placed,
            remaining,
            blocks,
        };

        // (4) short-circuit on remaining items.
        if state.short_circuited(instance, max_deform, enable_deform) {
            return None;
        }

        // (5) discard spaces that cannot host any remaining block.
        if !state.remaining_empty() {
            state.discard_dead_spaces();
        }
        Some(state)
    }

    fn discard_dead_spaces(&mut self) {
        if self.blocks.is_empty() {
            self.spaces.clear();
            return;
        }
        // Componentwise minimum block dimensions: a fast necessary test.
        let mut min_b = [i32::MAX; 3];
        for b in &self.blocks {
            for k in 0..3 {
                min_b[k] = min_b[k].min(b.size[k]);
            }
        }
        let blocks = &self.blocks;
        self.spaces.retain(|s| {
            let sz = s.size();
            if sz[0] < min_b[0] || sz[1] < min_b[1] || sz[2] < min_b[2] {
                return false;
            }
            blocks.iter().any(|b| Self::fits_block(s, b))
        });
    }

    /// Deterministic key used only for stable tie-breaking in the beam.
    pub fn tie_key(&self) -> (Vec<u32>, Vec<(u32, [i32; 3])>) {
        (
            self.remaining.clone(),
            self.placed
                .iter()
                .map(|p| (p.block.id as u32, p.p1))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_produces_six_parts_inside() {
        let space = Aabb::new([0, 0, 0], [10, 10, 10]);
        let cut = Aabb::new([2, 3, 4], [6, 7, 8]);
        let parts = State::split_space(&space, &cut);
        assert_eq!(parts.len(), 6);
        assert!(parts.iter().all(|p| space.contains(p)));
        assert!(parts.iter().all(|p| !p.intersects(&cut)));
    }

    #[test]
    fn anchor_prefers_origin() {
        let container = Aabb::new([0, 0, 0], [100, 100, 100]);
        let space = Aabb::new([10, 10, 10], [40, 50, 60]);
        let (idx, d) = State::anchor_corner(&space, &container);
        assert_eq!(idx, 0);
        assert_eq!(d, 30);
    }
}
