//! Axis-aligned bounding boxes and the AABB tree used by the cover
//! representation.
//!
//! The tree is a binary BVH rebuilt from a list of leaves.  A rebuild has the
//! same query semantics as the dynamically updated DBVT used here:
//! `query` performs a DFS over the tree and only descends into nodes whose AABB
//! overlaps the query box.  Rebuilding keeps the implementation deterministic
//! and makes every state transition a pure function of the state (important
//! for beam-search cloning).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Aabb {
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl Aabb {
    #[inline]
    pub fn new(min: [i32; 3], max: [i32; 3]) -> Self {
        Self { min, max }
    }

    #[inline]
    pub fn from_size(min: [i32; 3], size: [i32; 3]) -> Self {
        Self {
            min,
            max: [min[0] + size[0], min[1] + size[1], min[2] + size[2]],
        }
    }

    #[inline]
    pub fn size(&self) -> [i32; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    #[inline]
    pub fn volume(&self) -> i64 {
        let s = self.size();
        s[0] as i64 * s[1] as i64 * s[2] as i64
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        let s = self.size();
        s[0] <= 0 || s[1] <= 0 || s[2] <= 0
    }

    /// Strict overlap: touching faces do not count as an overlap.
    #[inline]
    pub fn intersects(&self, other: &Aabb) -> bool {
        self.max[0] > other.min[0]
            && other.max[0] > self.min[0]
            && self.max[1] > other.min[1]
            && other.max[1] > self.min[1]
            && self.max[2] > other.min[2]
            && other.max[2] > self.min[2]
    }

    /// `self` fully contains `other` (faces may coincide).
    #[inline]
    pub fn contains(&self, other: &Aabb) -> bool {
        self.min[0] <= other.min[0]
            && self.min[1] <= other.min[1]
            && self.min[2] <= other.min[2]
            && self.max[0] >= other.max[0]
            && self.max[1] >= other.max[1]
            && self.max[2] >= other.max[2]
    }

    #[inline]
    pub fn union(&self, other: &Aabb) -> Aabb {
        Aabb {
            min: [
                self.min[0].min(other.min[0]),
                self.min[1].min(other.min[1]),
                self.min[2].min(other.min[2]),
            ],
            max: [
                self.max[0].max(other.max[0]),
                self.max[1].max(other.max[1]),
                self.max[2].max(other.max[2]),
            ],
        }
    }

    /// Corner `idx` in 0..8; bit k set means the max side on axis k.
    #[inline]
    pub fn corner(&self, idx: usize) -> [i32; 3] {
        [
            if idx & 1 != 0 {
                self.max[0]
            } else {
                self.min[0]
            },
            if idx & 2 != 0 {
                self.max[1]
            } else {
                self.min[1]
            },
            if idx & 4 != 0 {
                self.max[2]
            } else {
                self.min[2]
            },
        ]
    }
}

/// One node of the AABB tree.  Interior nodes have `leaf_id == None`.
#[derive(Clone, Debug)]
struct Node {
    aabb: Aabb,
    left: Option<usize>,
    right: Option<usize>,
    leaf_id: Option<usize>,
}

/// Static (per-state) AABB tree.  Build it from the current list of AABBs and
/// query it with space query (iterative DFS).
#[derive(Clone, Debug, Default)]
pub struct AabbTree {
    nodes: Vec<Node>,
    root: Option<usize>,
}

impl AabbTree {
    pub fn build(leaves: impl IntoIterator<Item = (usize, Aabb)>) -> Self {
        let mut entries: Vec<(usize, Aabb)> = leaves.into_iter().collect();
        // Deterministic ordering before recursive median splits.
        entries.sort_by(|a, b| {
            a.1.min
                .cmp(&b.1.min)
                .then_with(|| a.1.max.cmp(&b.1.max))
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut tree = AabbTree::default();
        if entries.is_empty() {
            return tree;
        }
        let root = tree.build_rec(&mut entries);
        tree.root = Some(root);
        tree
    }

    fn build_rec(&mut self, entries: &mut [(usize, Aabb)]) -> usize {
        debug_assert!(!entries.is_empty());
        if entries.len() == 1 {
            let (id, aabb) = entries[0];
            let idx = self.nodes.len();
            self.nodes.push(Node {
                aabb,
                left: None,
                right: None,
                leaf_id: Some(id),
            });
            return idx;
        }

        // Split along the longest axis of the centroid bounds.
        let mut cmin = [i64::MAX; 3];
        let mut cmax = [i64::MIN; 3];
        for (_, a) in entries.iter() {
            for k in 0..3 {
                let c = a.min[k] as i64 + a.max[k] as i64;
                cmin[k] = cmin[k].min(c);
                cmax[k] = cmax[k].max(c);
            }
        }
        let mut axis = 0;
        let mut best = cmax[0] - cmin[0];
        for k in 1..3 {
            let d = cmax[k] - cmin[k];
            if d > best {
                best = d;
                axis = k;
            }
        }
        entries.sort_by(|a, b| {
            let ca = a.1.min[axis] as i64 + a.1.max[axis] as i64;
            let cb = b.1.min[axis] as i64 + b.1.max[axis] as i64;
            ca.cmp(&cb)
                .then_with(|| a.1.min.cmp(&b.1.min))
                .then_with(|| a.0.cmp(&b.0))
        });

        let mid = entries.len() / 2;
        let (left_entries, right_entries) = entries.split_at_mut(mid);
        let left = self.build_rec(left_entries);
        let right = self.build_rec(right_entries);
        let aabb = self.nodes[left].aabb.union(&self.nodes[right].aabb);
        let idx = self.nodes.len();
        self.nodes.push(Node {
            aabb,
            left: Some(left),
            right: Some(right),
            leaf_id: None,
        });
        idx
    }

    /// space query: return the IDs of all leaves overlapping `query`.
    pub fn query(&self, query: &Aabb) -> Vec<usize> {
        let mut out = Vec::new();
        let Some(root) = self.root else {
            return out;
        };
        let mut stack = vec![root];
        while let Some(idx) = stack.pop() {
            let node = &self.nodes[idx];
            if !node.aabb.intersects(query) {
                continue;
            }
            match node.leaf_id {
                Some(id) => out.push(id),
                None => {
                    if let Some(l) = node.left {
                        stack.push(l);
                    }
                    if let Some(r) = node.right {
                        stack.push(r);
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_is_strict() {
        let a = Aabb::new([0, 0, 0], [2, 2, 2]);
        let b = Aabb::new([2, 0, 0], [4, 2, 2]);
        assert!(!a.intersects(&b));
        let c = Aabb::new([1, 1, 1], [3, 3, 3]);
        assert!(a.intersects(&c));
    }

    #[test]
    fn tree_query_matches_bruteforce() {
        let boxes = [
            Aabb::new([0, 0, 0], [3, 3, 3]),
            Aabb::new([2, 2, 2], [5, 5, 5]),
            Aabb::new([10, 10, 10], [12, 12, 12]),
            Aabb::new([4, 0, 0], [6, 2, 2]),
        ];
        let tree = AabbTree::build(boxes.iter().copied().enumerate());
        let q = Aabb::new([2, 2, 2], [4, 4, 4]);
        let got = tree.query(&q);
        let want: Vec<usize> = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.intersects(&q))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(got, want);
    }
}
