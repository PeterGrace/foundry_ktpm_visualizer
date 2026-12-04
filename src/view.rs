//! Filtering, the model x region matrix, and sorting. Pure and UI-free.

use crate::model::{Quota, Scope, Unit};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters {
    pub query: String,
    /// None = all scopes.
    pub scope: Option<Scope>,
    /// Regions hidden by the user (empty = show all).
    pub hidden_regions: BTreeSet<String>,
    pub in_use_only: bool,
    pub hide_zero_limit: bool,
}

impl Filters {
    fn terms(&self) -> Vec<String> {
        self.query.split_whitespace().map(str::to_lowercase).collect()
    }

    fn scope_ok(&self, s: Scope) -> bool {
        self.scope.is_none_or(|f| f == s)
    }

    fn region_ok(&self, r: &str) -> bool {
        !self.hidden_regions.contains(r)
    }
}

/// Every term must occur (case-insensitive) in one of the fields.
fn matches(terms: &[String], fields: &[&str]) -> bool {
    terms
        .iter()
        .all(|t| fields.iter().any(|f| f.to_lowercase().contains(t.as_str())))
}

pub fn filter_flat<'a>(rows: &'a [Quota], f: &Filters) -> Vec<&'a Quota> {
    let terms = f.terms();
    rows.iter()
        .filter(|q| f.scope_ok(q.scope) && f.region_ok(&q.region))
        .filter(|q| !f.in_use_only || q.used > 0.0)
        .filter(|q| !f.hide_zero_limit || q.limit > 0.0)
        .filter(|q| {
            matches(
                &terms,
                &[
                    &q.label(),
                    &q.sku,
                    &q.provider,
                    &q.region,
                    &q.description,
                    q.scope.label(),
                ],
            )
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub used: f64,
    pub limit: f64,
}

impl Cell {
    pub fn available(&self) -> f64 {
        (self.limit - self.used).max(0.0)
    }
    pub fn utilization(&self) -> Option<f64> {
        (self.limit > 0.0).then(|| self.used / self.limit)
    }
}

/// One model+SKU across regions.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixRow {
    pub scope: Scope,
    pub provider: String,
    pub sku: String,
    pub model: String,
    pub pool: bool,
    pub description: String,
    pub unit: Unit,
    /// Keyed by region; absent = not offered there.
    pub cells: BTreeMap<String, Cell>,
}

// No cross-region totals: Global/Data Zone usage is reported identically in
// every region, so summing would overcount.
impl MatrixRow {
    pub fn in_use(&self) -> bool {
        self.cells.values().any(|c| c.used > 0.0)
    }
    /// Regions with a nonzero limit.
    pub fn offered(&self) -> usize {
        self.cells.values().filter(|c| c.limit > 0.0).count()
    }
    /// Highest utilization in any region.
    pub fn peak_util(&self) -> Option<f64> {
        self.cells.values().filter_map(Cell::utilization).max_by(f64::total_cmp)
    }
    /// Region with the most headroom; ties go to the alphabetically first.
    pub fn best_region(&self) -> Option<(&str, f64)> {
        self.cells.iter().filter(|(_, c)| c.available() > 0.0).fold(
            None,
            |best: Option<(&str, f64)>, (r, c)| match best {
                Some((_, a)) if a >= c.available() => best,
                _ => Some((r.as_str(), c.available())),
            },
        )
    }
    /// Every region tied for the most headroom (empty when none is free).
    pub fn best_regions(&self) -> Vec<&str> {
        let Some((_, max)) = self.best_region() else {
            return Vec::new();
        };
        self.cells
            .iter()
            .filter(|(_, c)| c.available() == max)
            .map(|(r, _)| r.as_str())
            .collect()
    }
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.provider, self.sku, self.model)
    }
}

/// Group quotas into rows per (scope, provider, sku, model) over visible regions.
pub fn build_matrix(rows: &[Quota], f: &Filters) -> Vec<MatrixRow> {
    let mut map: BTreeMap<(Scope, String), MatrixRow> = BTreeMap::new();
    for q in rows.iter().filter(|q| f.scope_ok(q.scope) && f.region_ok(&q.region)) {
        let k = (q.scope, q.key());
        let row = map.entry(k).or_insert_with(|| MatrixRow {
            scope: q.scope,
            provider: q.provider.clone(),
            sku: q.sku.clone(),
            model: q.label(),
            pool: q.pool,
            description: q.description.clone(),
            unit: q.unit,
            cells: BTreeMap::new(),
        });
        row.cells.insert(
            q.region.clone(),
            Cell {
                used: q.used,
                limit: q.limit,
            },
        );
    }
    let terms = f.terms();
    map.into_values()
        .filter(|r| !f.in_use_only || r.in_use())
        .filter(|r| !f.hide_zero_limit || r.offered() > 0)
        .filter(|r| {
            matches(
                &terms,
                &[&r.model, &r.sku, &r.provider, &r.description, r.scope.label()],
            )
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatrixCol {
    Model,
    Sku,
    Offered,
    Peak,
    Best,
    /// Headroom in this region.
    Region(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlatCol {
    Region,
    Scope,
    Sku,
    Provider,
    Model,
    Used,
    Limit,
    Available,
    Util,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort<C> {
    pub col: C,
    pub dir: Dir,
}

impl<C: PartialEq> Sort<C> {
    /// Header click: same column flips direction; new column starts with `default`.
    pub fn toggle(&mut self, col: C, default: Dir) {
        if self.col == col {
            self.dir = match self.dir {
                Dir::Asc => Dir::Desc,
                Dir::Desc => Dir::Asc,
            };
        } else {
            self.col = col;
            self.dir = default;
        }
    }
}

/// Missing values sort last in either direction.
fn cmp_opt(a: Option<f64>, b: Option<f64>, dir: Dir) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => apply(x.total_cmp(&y), dir),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn apply(o: Ordering, dir: Dir) -> Ordering {
    match dir {
        Dir::Asc => o,
        Dir::Desc => o.reverse(),
    }
}

fn text(a: &str, b: &str, dir: Dir) -> Ordering {
    apply(a.to_lowercase().cmp(&b.to_lowercase()), dir)
}

pub fn sort_matrix(rows: &mut [MatrixRow], s: &Sort<MatrixCol>) {
    rows.sort_by(|a, b| {
        let o = match &s.col {
            MatrixCol::Model => text(&a.model, &b.model, s.dir),
            MatrixCol::Sku => text(&a.sku, &b.sku, s.dir),
            MatrixCol::Offered => apply(a.offered().cmp(&b.offered()), s.dir),
            MatrixCol::Peak => cmp_opt(a.peak_util(), b.peak_util(), s.dir),
            MatrixCol::Best => cmp_opt(a.best_region().map(|b| b.1), b.best_region().map(|b| b.1), s.dir),
            MatrixCol::Region(r) => cmp_opt(
                a.cells.get(r).map(Cell::available),
                b.cells.get(r).map(Cell::available),
                s.dir,
            ),
        };
        o.then_with(|| a.model.cmp(&b.model)).then_with(|| a.sku.cmp(&b.sku))
    });
}

pub fn sort_flat(rows: &mut [&Quota], s: &Sort<FlatCol>) {
    rows.sort_by(|a, b| {
        let o = match s.col {
            FlatCol::Region => text(&a.region, &b.region, s.dir),
            FlatCol::Scope => apply(a.scope.cmp(&b.scope), s.dir),
            FlatCol::Sku => text(&a.sku, &b.sku, s.dir),
            FlatCol::Provider => text(&a.provider, &b.provider, s.dir),
            FlatCol::Model => text(&a.label(), &b.label(), s.dir),
            FlatCol::Used => cmp_opt(Some(a.used), Some(b.used), s.dir),
            FlatCol::Limit => cmp_opt(Some(a.limit), Some(b.limit), s.dir),
            FlatCol::Available => cmp_opt(Some(a.available()), Some(b.available()), s.dir),
            FlatCol::Util => cmp_opt(a.utilization(), b.utilization(), s.dir),
        };
        o.then_with(|| a.model.cmp(&b.model))
            .then_with(|| a.region.cmp(&b.region))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::parse_file;

    fn data() -> Vec<Quota> {
        let fx = include_str!("../tests/fixtures/ktpm-testregion.json");
        let mut v = parse_file("eastus", fx).unwrap();
        // Second region: same SKUs, half the usage.
        v.extend(parse_file("westus", fx).unwrap().into_iter().map(|mut q| {
            q.used /= 2.0;
            q
        }));
        v
    }

    #[test]
    fn search_requires_every_term() {
        let d = data();
        let f = Filters {
            query: "opus GLOBAL".into(),
            ..Default::default()
        };
        let hits = filter_flat(&d, &f);
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter()
                .all(|q| q.model == "claude-opus-5-5" && q.scope == Scope::Global)
        );
        let none = Filters {
            query: "opus nosuchthing".into(),
            ..Default::default()
        };
        assert!(filter_flat(&d, &none).is_empty());
    }

    #[test]
    fn matrix_groups_regions_and_picks_best() {
        let d = data();
        let m = build_matrix(
            &d,
            &Filters {
                query: "opus".into(),
                scope: Some(Scope::Global),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].cells.len(), 2);
        // westus has half the usage, so more headroom.
        assert_eq!(m[0].best_region(), Some(("westus", 16_500.0)));
        assert_eq!(m[0].best_regions(), vec!["westus"]);
        // Equal headroom everywhere: every region ties.
        let tied = build_matrix(
            &d,
            &Filters {
                query: "fireworks".into(),
                in_use_only: false,
                ..Default::default()
            },
        );
        let mut row = tied[0].clone();
        for c in row.cells.values_mut() {
            c.used = 0.0;
        }
        assert_eq!(row.best_regions(), vec!["eastus", "westus"]);
    }

    #[test]
    fn in_use_keeps_whole_row_and_hidden_regions_drop_columns() {
        let d = data();
        let mut f = Filters {
            in_use_only: true,
            ..Default::default()
        };
        let m = build_matrix(&d, &f);
        assert!(m.iter().all(|r| r.in_use() && r.cells.len() == 2));
        f.hidden_regions.insert("westus".into());
        assert!(build_matrix(&d, &f).iter().all(|r| r.cells.keys().eq(["eastus"])));
    }

    /// For each sortable column: rows are ordered, and missing values come last both ways.
    #[test]
    fn sorting_orders_and_puts_missing_last() {
        let d = data();
        for dir in [Dir::Asc, Dir::Desc] {
            let mut rows = filter_flat(&d, &Filters::default());
            sort_flat(
                &mut rows,
                &Sort {
                    col: FlatCol::Util,
                    dir,
                },
            );
            let utils: Vec<Option<f64>> = rows.iter().map(|q| q.utilization()).collect();
            let first_none = utils.iter().position(Option::is_none).unwrap_or(utils.len());
            assert!(utils[first_none..].iter().all(Option::is_none));
            let vals: Vec<f64> = utils[..first_none].iter().map(|u| u.unwrap()).collect();
            assert!(vals.windows(2).all(|w| match dir {
                Dir::Asc => w[0] <= w[1],
                Dir::Desc => w[0] >= w[1],
            }));

            let mut m = build_matrix(&d, &Filters::default());
            sort_matrix(
                &mut m,
                &Sort {
                    col: MatrixCol::Model,
                    dir,
                },
            );
            let names: Vec<String> = m.iter().map(|r| r.model.to_lowercase()).collect();
            assert!(names.windows(2).all(|w| match dir {
                Dir::Asc => w[0] <= w[1],
                Dir::Desc => w[0] >= w[1],
            }));
        }
    }

    #[test]
    fn toggle_flips_then_resets() {
        let mut s = Sort {
            col: FlatCol::Model,
            dir: Dir::Asc,
        };
        s.toggle(FlatCol::Model, Dir::Asc);
        assert_eq!(s.dir, Dir::Desc);
        s.toggle(FlatCol::Used, Dir::Desc);
        assert_eq!((s.col, s.dir), (FlatCol::Used, Dir::Desc));
    }
}

#[cfg(test)]
mod regression {
    use super::*;
    use crate::model::parse_file;

    /// `x` and `x.Azure` are separate Azure quotas; neither may overwrite the other.
    #[test]
    fn azure_variant_is_not_merged() {
        let d = parse_file("eastus", include_str!("../tests/fixtures/ktpm-testregion.json")).unwrap();
        let m = build_matrix(
            &d,
            &Filters {
                query: "haiku".into(),
                ..Default::default()
            },
        );
        let mut used: Vec<f64> = m.iter().map(|r| r.cells["eastus"].used).collect();
        used.sort_by(f64::total_cmp);
        assert_eq!(used, vec![0.0, 11_999.0]);
    }
}
