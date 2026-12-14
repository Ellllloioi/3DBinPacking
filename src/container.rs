//! Packaging-material preprocessing:
//!   * bag conversion (bag -> "box" with controlled height growth), and
//!   * the candidate selection strategy.

use crate::model::{ConsumableKind, Instance, Order};

#[derive(Clone, Debug)]
pub struct ContainerSpec {
    pub consumable_id: usize,
    pub name: String,
    pub kind: ConsumableKind,
    pub price: Option<f64>,
    pub l: i32,
    pub w: i32,
    pub h: i32,
    /// Denominator used by the load-ratio objective and by box-selection Step 3.
    /// For a bag this is the volume of its largest convertible box, `V_bag`
    /// (reference volume); for a box it is `L*W*H`.
    pub max_volume: i64,
    /// Actual inner volume of this concrete box (for a converted bag this is
    /// `l*w*h`, which is <= `max_volume`).
    pub actual_volume: i64,
    /// Original bag dimensions `(L, W, H)`, when this is a converted bag.
    pub bag_origin: Option<[i32; 3]>,
}

impl ContainerSpec {
    #[inline]
    pub fn dims(&self) -> [i32; 3] {
        [self.l, self.w, self.h]
    }
}

/// Largest volume a bag can enclose.
///
/// The analytic optimum is known; because all model dimensions are
/// integers, we enumerate `h` on 1..=min(L,W) and return the exact integer
/// maximum.  This also guarantees `max_volume >= actual_volume` for every
/// enumerated conversion.
pub fn bag_max_volume(l: i32, w: i32) -> i64 {
    let h_end = l.min(w).max(1);
    let mut best = 0i64;
    for h in 1..=h_end {
        let l_box = l - h;
        let w_box = w - h;
        if l_box > 0 && w_box > 0 {
            best = best.max(l_box as i64 * w_box as i64 * h as i64);
        }
    }
    best
}

/// Bag conversion.  `d_min` is the minimum of all three dimensions of all items
/// in the order; the height grows by `step` (`step` parameter, default 4).
pub fn convert_bags_for_order(instance: &Instance, order: &Order, step: i32) -> Vec<ContainerSpec> {
    let mut d_min = i32::MAX;
    for &(sku, _) in &order.items {
        let s = &instance.skus[sku];
        d_min = d_min.min(s.l).min(s.w).min(s.h);
    }
    if d_min == i32::MAX {
        d_min = 1;
    }
    d_min = d_min.max(1);

    let mut out = Vec::new();
    for c in &instance.consumables {
        match c.kind {
            ConsumableKind::Box => out.push(ContainerSpec {
                consumable_id: c.id,
                name: c.name.clone(),
                kind: ConsumableKind::Box,
                price: c.price,
                l: c.l,
                w: c.w,
                h: c.h,
                max_volume: c.l as i64 * c.w as i64 * c.h as i64,
                actual_volume: c.l as i64 * c.w as i64 * c.h as i64,
                bag_origin: None,
            }),
            ConsumableKind::Bag => {
                // A flat bag of face size (A, B) and nominal height 1 mm
                // converts to (A-h, B-h, h).  The reference volume is
                // max_h h*(A-h)*(B-h), so every converted box has
                // actual_volume <= max_volume.
                let h_end = c.l.min(c.w);
                let max_vol = bag_max_volume(c.l, c.w);
                let mut h = d_min;
                let mut seen = std::collections::BTreeSet::new();
                while h <= h_end {
                    let l_box = c.l - h;
                    let w_box = c.w - h;
                    if l_box > 0 && w_box > 0 && seen.insert((l_box, w_box, h)) {
                        out.push(ContainerSpec {
                            consumable_id: c.id,
                            name: c.name.clone(),
                            kind: ConsumableKind::Bag,
                            price: c.price,
                            l: l_box,
                            w: w_box,
                            h,
                            max_volume: max_vol,
                            actual_volume: l_box as i64 * w_box as i64 * h as i64,
                            bag_origin: Some([c.l, c.w, c.h]),
                        });
                    }
                    h += step.max(1);
                }
                // Also include the analytic maximum-volume conversion.
                let z = {
                    let (lf, wf) = (c.l as f64, c.w as f64);
                    ((lf + wf - ((lf - wf) * (lf - wf) + lf * wf).sqrt()) / 3.0).round() as i32
                };
                if z > 0 {
                    let l_box = c.l - z;
                    let w_box = c.w - z;
                    if l_box > 0 && w_box > 0 && seen.insert((l_box, w_box, z)) {
                        out.push(ContainerSpec {
                            consumable_id: c.id,
                            name: c.name.clone(),
                            kind: ConsumableKind::Bag,
                            price: c.price,
                            l: l_box,
                            w: w_box,
                            h: z,
                            max_volume: max_vol,
                            actual_volume: l_box as i64 * w_box as i64 * z as i64,
                            bag_origin: Some([c.l, c.w, c.h]),
                        });
                    }
                }
            }
        }
    }
    out
}

/// Sorted candidates, smallest reference volume first.
///
/// All variants of one bag share the same denominator `V_bag`, so the load
/// ratio of a complete packing does not depend on which variant is chosen.
/// Within one `max_volume` group we therefore try the largest actual inner
/// volume first (it is the most likely to fit); ties are deterministic.
pub fn sorted_containers(mut containers: Vec<ContainerSpec>) -> Vec<ContainerSpec> {
    containers.sort_by(|a, b| {
        a.max_volume
            .cmp(&b.max_volume)
            .then_with(|| b.actual_volume.cmp(&a.actual_volume))
            .then_with(|| a.consumable_id.cmp(&b.consumable_id))
            .then_with(|| a.l.cmp(&b.l))
            .then_with(|| a.w.cmp(&b.w))
            .then_with(|| a.h.cmp(&b.h))
    });
    containers
}

/// A necessary (rotation-aware) dimension test: if the sorted container
/// dimensions cannot dominate the sorted dimensions of the largest item, no
/// packing of that item exists.
pub fn fits_largest_item(
    container: &ContainerSpec,
    instance: &Instance,
    order: &Order,
    max_deform: f64,
) -> bool {
    let mut c = container.dims();
    c.sort_unstable();
    let mut worst = [0i32; 3];
    for &(sku, qty) in &order.items {
        if qty == 0 {
            continue;
        }
        let s = &instance.skus[sku];
        let mut d = if s.deformable {
            let f = 1.0 - max_deform;
            [
                (s.l as f64 * f).ceil() as i32,
                (s.w as f64 * f).ceil() as i32,
                (s.h as f64 * f).ceil() as i32,
            ]
        } else {
            [s.l, s.w, s.h]
        };
        d.sort_unstable();
        for k in 0..3 {
            worst[k] = worst[k].max(d[k]);
        }
    }
    (0..3).all(|k| c[k] >= worst[k])
}

/// First container (in ascending max-volume order) whose volume dominates the
/// order volume.  This is the load-ratio upper bound used by the experiments.
pub fn volume_upper_bound(
    instance: &Instance,
    order: &Order,
    include_bags: bool,
) -> Option<(f64, String)> {
    let order_vol = instance.order_original_volume(order);
    let mut candidates: Vec<ContainerSpec> = Vec::new();
    for c in &instance.consumables {
        match c.kind {
            ConsumableKind::Box => candidates.push(ContainerSpec {
                consumable_id: c.id,
                name: c.name.clone(),
                kind: ConsumableKind::Box,
                price: c.price,
                l: c.l,
                w: c.w,
                h: c.h,
                max_volume: c.l as i64 * c.w as i64 * c.h as i64,
                actual_volume: c.l as i64 * c.w as i64 * c.h as i64,
                bag_origin: None,
            }),
            ConsumableKind::Bag if include_bags => {
                candidates.push(ContainerSpec {
                    consumable_id: c.id,
                    name: c.name.clone(),
                    kind: ConsumableKind::Bag,
                    price: c.price,
                    l: c.l,
                    w: c.w,
                    h: c.h,
                    max_volume: bag_max_volume(c.l, c.w),
                    actual_volume: 0,
                    bag_origin: Some([c.l, c.w, c.h]),
                });
            }
            ConsumableKind::Bag => {}
        }
    }
    sorted_containers(candidates)
        .into_iter()
        .find(|c| c.max_volume >= order_vol)
        .map(|c| (order_vol as f64 / c.max_volume as f64, c.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bag_volume_matches_reference_formula() {
        // 250 x 190 bag: z = round((440 - sqrt(60^2 + 47500)) / 3) = 71
        let v = bag_max_volume(250, 190);
        assert_eq!(v, (250 - 71) as i64 * (190 - 71) as i64 * 71);
    }
}
