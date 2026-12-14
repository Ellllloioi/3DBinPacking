//! Instance data model and CSV loading.
//!
//! The three input tables are `sku数据.csv`, `耗材数据.csv` and
//! `订单数据.csv`.  Files may be UTF-8 or GBK; `parse_csv` tries UTF-8 first
//! and falls back to GBK, so no manual pre-conversion is required.
//!
//! `耗材数据.csv` may contain an optional `价格元` column.  When it is present,
//! each consumable carries its price and the run report can total the cost.
//! When it is absent, prices are simply unavailable; the solver never invents
//! a price.

use encoding_rs::GBK;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Sku {
    pub l: i32,
    pub w: i32,
    pub h: i32,
    pub deformable: bool,
}

impl Sku {
    #[inline]
    pub fn dims(&self) -> [i32; 3] {
        [self.l, self.w, self.h]
    }

    #[inline]
    pub fn volume(&self) -> i64 {
        self.l as i64 * self.w as i64 * self.h as i64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsumableKind {
    Box,
    Bag,
}

#[derive(Clone, Debug)]
pub struct Consumable {
    pub id: usize,
    pub name: String,
    pub kind: ConsumableKind,
    pub l: i32,
    pub w: i32,
    pub h: i32,
    /// `价格元` from the consumable table, when that column is present.
    pub price: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Order {
    pub id: usize,
    /// (sku id, quantity), sorted by sku id.
    pub items: Vec<(usize, u32)>,
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub skus: Vec<Sku>,
    pub consumables: Vec<Consumable>,
    pub orders: Vec<Order>,
}

fn split_csv_line(line: &str) -> Vec<String> {
    // The case files contain no quoted commas; keep the parser deliberately
    // small and predictable.
    line.split(',').map(|s| s.trim().to_string()).collect()
}

fn parse_csv(path: &Path) -> Result<Vec<Vec<String>>, String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    // Try UTF-8 first; fall back to GBK.  This handles mixed input encodings
    // without a manual pre-conversion step.
    let text: String = match std::str::from_utf8(&bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (decoded, _, had_errors) = GBK.decode(&bytes);
            if had_errors {
                return Err(format!(
                    "{} is neither valid UTF-8 nor valid GBK",
                    path.display()
                ));
            }
            decoded.into_owned()
        }
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text.as_str());
    Ok(text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .map(split_csv_line)
        .collect())
}

fn header_index(header: &[String], name: &str) -> Option<usize> {
    header.iter().position(|h| h.trim() == name)
}

impl Instance {
    pub fn load(data_dir: impl AsRef<Path>) -> Result<Self, String> {
        let data_dir = data_dir.as_ref();

        // ---- SKU ----
        let rows = parse_csv(&data_dir.join("sku数据.csv"))?;
        if rows.is_empty() {
            return Err("empty sku file".into());
        }
        let header = &rows[0];
        let i_id = header_index(header, "SKU编码").unwrap_or(1);
        let i_l = header_index(header, "长").unwrap_or(2);
        let i_w = header_index(header, "宽").unwrap_or(3);
        let i_h = header_index(header, "高").unwrap_or(4);
        let i_def = header_index(header, "SKU是否可以变形").unwrap_or(5);
        let mut skus = Vec::new();
        for row in &rows[1..] {
            if row.len() <= i_def {
                continue;
            }
            let id = row[i_id]
                .parse::<usize>()
                .map_err(|e| format!("sku id: {e}"))?;
            let l = row[i_l].parse::<i32>().map_err(|e| format!("sku l: {e}"))?;
            let w = row[i_w].parse::<i32>().map_err(|e| format!("sku w: {e}"))?;
            let h = row[i_h].parse::<i32>().map_err(|e| format!("sku h: {e}"))?;
            let deformable = row[i_def].trim() == "1";
            if id != skus.len() {
                return Err(format!(
                    "SKU ids must be contiguous from 0: expected {}, got {}",
                    skus.len(),
                    id
                ));
            }
            skus.push(Sku {
                l,
                w,
                h,
                deformable,
            });
        }

        // ---- consumables ----
        let rows = parse_csv(&data_dir.join("耗材数据.csv"))?;
        if rows.is_empty() {
            return Err("empty consumable file".into());
        }
        let header = &rows[0];
        let i_name = header_index(header, "耗材名称").unwrap_or(0);
        let i_type = header_index(header, "耗材类型").unwrap_or(1);
        let i_l = header_index(header, "长").unwrap_or(2);
        let i_w = header_index(header, "宽").unwrap_or(3);
        let i_h = header_index(header, "高").unwrap_or(4);
        let i_price = header_index(header, "价格元");
        let mut consumables = Vec::new();
        for row in &rows[1..] {
            if row.len() <= i_h {
                continue;
            }
            let id = consumables.len();
            let kind = match row[i_type].trim() {
                "袋" | "袋子" => ConsumableKind::Bag,
                "箱" | "箱子" => ConsumableKind::Box,
                other => return Err(format!("unknown consumable type: {other}")),
            };
            let price = match i_price {
                Some(i) => match row.get(i).map(|s| s.trim()).unwrap_or("") {
                    "" => None,
                    value => Some(
                        value
                            .parse::<f64>()
                            .map_err(|e| format!("consumable price {value}: {e}"))?,
                    ),
                },
                None => None,
            };
            consumables.push(Consumable {
                id,
                name: row[i_name].clone(),
                kind,
                l: row[i_l].parse().map_err(|e| format!("consumable l: {e}"))?,
                w: row[i_w].parse().map_err(|e| format!("consumable w: {e}"))?,
                h: row[i_h].parse().map_err(|e| format!("consumable h: {e}"))?,
                price,
            });
        }

        // ---- orders ----
        let rows = parse_csv(&data_dir.join("订单数据.csv"))?;
        if rows.is_empty() {
            return Err("empty order file".into());
        }
        let header = &rows[0];
        let i_order = header_index(header, "订单号").unwrap_or(1);
        let i_sku = header_index(header, "SKU编码").unwrap_or(2);
        let i_qty = header_index(header, "数量").unwrap_or(3);
        // Orders are contiguous in the distributed file; use a map anyway.
        let mut by_order: std::collections::BTreeMap<usize, Vec<(usize, u32)>> =
            std::collections::BTreeMap::new();
        for row in &rows[1..] {
            if row.len() <= i_qty {
                continue;
            }
            let order_id: usize = row[i_order].parse().map_err(|e| format!("order id: {e}"))?;
            let sku_id: usize = row[i_sku].parse().map_err(|e| format!("order sku: {e}"))?;
            let qty: u32 = row[i_qty].parse().map_err(|e| format!("order qty: {e}"))?;
            if sku_id >= skus.len() {
                return Err(format!("order {order_id}: sku {sku_id} out of range"));
            }
            by_order.entry(order_id).or_default().push((sku_id, qty));
        }
        if by_order.is_empty() {
            return Err("no orders".into());
        }
        let max_id = *by_order.keys().next_back().unwrap();
        let mut orders = Vec::with_capacity(max_id + 1);
        for id in 0..=max_id {
            let mut items = by_order.remove(&id).unwrap_or_default();
            items.sort_unstable_by_key(|x| x.0);
            // Merge duplicated (order, sku) rows.
            let mut merged: Vec<(usize, u32)> = Vec::new();
            for (sku, qty) in items {
                if let Some(last) = merged.last_mut() {
                    if last.0 == sku {
                        last.1 += qty;
                        continue;
                    }
                }
                merged.push((sku, qty));
            }
            orders.push(Order { id, items: merged });
        }

        Ok(Instance {
            skus,
            consumables,
            orders,
        })
    }

    pub fn order_counts(&self, order: &Order) -> Vec<u32> {
        let mut counts = vec![0u32; self.skus.len()];
        for &(sku, qty) in &order.items {
            counts[sku] = qty;
        }
        counts
    }

    /// Total original volume of an order (used for the load-ratio upper bound).
    pub fn order_original_volume(&self, order: &Order) -> i64 {
        order
            .items
            .iter()
            .map(|&(sku, qty)| self.skus[sku].volume() * qty as i64)
            .sum()
    }

    /// Total volume after the maximum allowed deformation on every deformable
    /// item (used only as a necessary feasibility filter).
    pub fn order_min_volume(&self, order: &Order, max_deform: f64) -> i64 {
        order
            .items
            .iter()
            .map(|&(sku, qty)| {
                let s = &self.skus[sku];
                let v = if s.deformable {
                    let f = 1.0 - max_deform;
                    (s.l as f64 * f).ceil() as i64
                        * (s.w as f64 * f).ceil() as i64
                        * (s.h as f64 * f).ceil() as i64
                } else {
                    s.volume()
                };
                v * qty as i64
            })
            .sum()
    }
}
