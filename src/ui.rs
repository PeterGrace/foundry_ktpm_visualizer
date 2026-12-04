//! Dashboard UI.

use crate::Snapshot;
use crate::components::badge::{Badge, BadgeVariant};
use crate::components::card::{Card, CardContent, CardDescription, CardHeader, CardTitle};
use crate::components::input::Input;
use crate::components::progress::Progress;
use crate::components::skeleton::Skeleton;
use crate::components::switch::Switch;
use crate::components::tabs::{TabContent, TabList, TabTrigger, Tabs};
use crate::components::toggle_group::{ToggleGroup, ToggleItem};
use crate::components::tooltip::{Tooltip, TooltipContent, TooltipTrigger};
use crate::model::{Quota, Scope, compact};
use crate::view::{
    Dir, Filters, FlatCol, MatrixCol, MatrixRow, Sort, build_matrix, filter_flat, sort_flat, sort_matrix,
};
use dioxus::prelude::*;
use dioxus_primitives::ContentSide;
use std::collections::{BTreeSet, HashSet};

/// Utilization band for colouring.
fn level(u: Option<f64>) -> &'static str {
    match u {
        None => "none",
        Some(u) if u >= 0.9 => "hot",
        Some(u) if u >= 0.6 => "warn",
        Some(u) if u > 0.0 => "ok",
        Some(_) => "idle",
    }
}

fn pct(u: Option<f64>) -> String {
    u.map(|u| format!("{:.0}%", u * 100.0)).unwrap_or_else(|| "–".into())
}

#[component]
pub fn Loading() -> Element {
    rsx! {
        div { class: "shell",
            Skeleton { class: "sk-hero" }
            div { class: "kpis",
                for i in 0..4 {
                    Skeleton { key: "{i}", class: "sk-kpi" }
                }
            }
            Skeleton { class: "sk-table" }
        }
    }
}

#[component]
pub fn LoadError(message: String) -> Element {
    rsx! {
        div { class: "shell",
            Card { "data-kind": "error",
                CardHeader {
                    CardTitle { "Couldn't load quota data" }
                    CardDescription { "{message}" }
                }
                CardContent {
                    p {
                        "Put the "
                        code { "ktpm-<region>.json" }
                        " files in "
                        code { "public/data/" }
                        " and run "
                        code { "scripts/update-manifest.sh" }
                        "."
                    }
                }
            }
        }
    }
}

#[component]
pub fn Dashboard(
    snapshot: ReadSignal<Snapshot>,
    refreshing: bool,
    refresh_error: Option<String>,
    onrefresh: EventHandler<()>,
) -> Element {
    // Data memos read `snapshot`, so a reload recomputes them; UI state lives in
    // signals below and survives it.

    let mut query = use_signal(String::new);
    let mut scope = use_signal(|| None::<Scope>);
    let mut hidden = use_signal(BTreeSet::<String>::new);
    let mut in_use = use_signal(|| false);
    let mut hide_zero = use_signal(|| true);
    let mut tab = use_signal(|| Some("matrix".to_string()));
    let msort = use_signal(|| Sort {
        col: MatrixCol::Model,
        dir: Dir::Asc,
    });
    let fsort = use_signal(|| Sort {
        col: FlatCol::Util,
        dir: Dir::Desc,
    });

    let filters = use_memo(move || Filters {
        query: query(),
        scope: scope(),
        hidden_regions: hidden(),
        in_use_only: in_use(),
        hide_zero_limit: hide_zero(),
    });

    let matrix = use_memo(move || {
        let mut m = build_matrix(&snapshot.read().quotas, &filters.read());
        sort_matrix(&mut m, &msort.read());
        m
    });
    let flat = use_memo(move || {
        let snap = snapshot.read();
        let mut rows = filter_flat(&snap.quotas, &filters.read());
        sort_flat(&mut rows, &fsort.read());
        rows.into_iter().cloned().collect::<Vec<Quota>>()
    });

    let regions = use_memo(move || snapshot.read().manifest.regions.clone());
    let visible_regions = use_memo(move || {
        let h = hidden.read();
        regions
            .read()
            .iter()
            .filter(|r| !h.contains(*r))
            .cloned()
            .collect::<Vec<_>>()
    });
    let region_pressed = use_memo(move || {
        let h = hidden.read();
        Some(
            regions
                .read()
                .iter()
                .enumerate()
                .filter(|(_, r)| !h.contains(*r))
                .map(|(i, _)| i)
                .collect::<HashSet<_>>(),
        )
    });
    let scope_pressed = use_memo(move || {
        let i = scope()
            .map(|s| Scope::ALL.iter().position(|x| *x == s).unwrap_or(0) + 1)
            .unwrap_or(0);
        Some(HashSet::from([i]))
    });

    // KPIs per quota, not per region row: shared usage repeats in every region.
    let snap = snapshot.read();
    let all = build_matrix(&snap.quotas, &Filters::default());
    let models: BTreeSet<&str> = all
        .iter()
        .filter(|r| r.scope != Scope::Account && !r.pool && r.offered() > 0)
        .map(|r| r.model.as_str())
        .collect();
    let model_count = models.len();
    let active = all.iter().filter(|r| r.scope != Scope::Account && r.in_use()).count();
    let mut hot: Vec<MatrixRow> = all
        .into_iter()
        .filter(|r| r.scope != Scope::Account && r.peak_util().is_some_and(|u| u >= 0.9))
        .collect();
    hot.sort_by(|a, b| {
        b.peak_util()
            .partial_cmp(&a.peak_util())
            .unwrap()
            .then(a.model.cmp(&b.model))
    });
    let hot_count = hot.len();
    hot.truncate(8);
    let live = snap.manifest.live;
    let stamp = if live {
        snap.fetched_at.clone()
    } else {
        snap.manifest.generated.clone()
    }
    .unwrap_or_else(|| "unknown".into());
    let cache_note = snap.cache.map(|c| format!(" ({c})")).unwrap_or_default();
    let errors = snap.errors.clone();
    drop(snap);
    let rg_all = regions();
    let matrix_count = matrix.read().len();
    let flat_count = flat.read().len();

    rsx! {
        div { class: "shell",
            header { class: "hero",
                div { class: "brand",
                    div { class: "logo", "◈" }
                    div {
                        h1 { "Foundry Quota Atlas" }
                        p { class: "sub",
                            "Azure AI Foundry model quota and usage by region · "
                            if live {
                                span { class: "fresh",
                                    "Live · fetched from Azure "
                                    span { class: "mono", "{stamp}" }
                                    "{cache_note}"
                                }
                            } else {
                                "snapshot "
                                span { class: "mono", "{stamp}" }
                            }
                        }
                    }
                }
                if live {
                    button {
                        class: "refresh",
                        r#type: "button",
                        disabled: refreshing,
                        aria_busy: refreshing,
                        onclick: move |_| onrefresh.call(()),
                        if refreshing { "Refreshing…" } else { "↻ Refresh" }
                    }
                }
                div { class: "legend",
                    for s in [Scope::Global, Scope::DataZone, Scope::Regional] {
                        Tooltip { key: "{s.class()}", class: "legend-anchor",
                            TooltipTrigger { class: "legend-pill {s.class()}",
                                span { class: "dot" }
                                "{s.label()}"
                            }
                            TooltipContent { side: ContentSide::Bottom, class: "tip", "{s.blurb()}" }
                        }
                    }
                }
            }

            if let Some(e) = refresh_error {
                div { class: "banner", role: "alert",
                    strong { "Refresh failed; showing the last data: " }
                    "{e}"
                }
            }
            if !errors.is_empty() {
                div { class: "banner", role: "alert",
                    strong { "Some regions failed to load: " }
                    "{errors.join(\" · \")}"
                }
            }

            section { class: "kpis",
                Kpi { label: "Regions", value: rg_all.len().to_string(), note: rg_all.join(" · ") }
                Kpi { label: "Models with quota", value: model_count.to_string(), note: "excluding shared pools" }
                Kpi { label: "Quotas in use", value: active.to_string(), note: "distinct model × SKU" }
                Kpi { label: "At ≥ 90% of quota", value: hot_count.to_string(), note: "need a quota increase or another region", tone: "hot" }
            }

            if !hot.is_empty() {
                Card { "data-kind": "hotspots",
                    CardHeader {
                        CardTitle { "Hot spots" }
                        CardDescription { "Quotas at ≥ 90% in at least one region. Click one to search for that model." }
                    }
                    CardContent {
                        div { class: "hot-list",
                            for r in hot {
                                HotItem { key: "{r.key()}", row: r, onpick: move |m| query.set(m) }
                            }
                        }
                    }
                }
            }

            div { class: "toolbar",
                div { class: "search",
                    span { class: "search-icon", "⌕" }
                    Input {
                        r#type: "search",
                        placeholder: "Search models, SKUs, providers, regions…  (e.g. \"opus global\")",
                        value: "{query}",
                        oninput: move |e: FormEvent| query.set(e.value()),
                        aria_label: "Search quotas",
                    }
                }
                div { class: "filters",
                    ToggleGroup {
                        pressed: scope_pressed,
                        on_pressed_change: move |set: HashSet<usize>| {
                            let i = set.into_iter().next().unwrap_or(0);
                            scope.set(if i == 0 { None } else { Scope::ALL.get(i - 1).copied() });
                        },
                        ToggleItem { index: 0usize, "All" }
                        for (i, s) in Scope::ALL.iter().enumerate() {
                            ToggleItem { key: "{s.class()}", index: i + 1, class: "scope-toggle {s.class()}", "{s.label()}" }
                        }
                    }
                    ToggleGroup {
                        allow_multiple_pressed: true,
                        pressed: region_pressed,
                        on_pressed_change: move |set: HashSet<usize>| {
                            hidden.set(
                                regions.read().iter().enumerate().filter(|(i, _)| !set.contains(i)).map(|(_, r)| r.clone()).collect(),
                            );
                        },
                        for (i, r) in rg_all.iter().enumerate() {
                            ToggleItem { key: "{r}", index: i, class: "mono", "{r}" }
                        }
                    }
                    label { class: "switch-label",
                        Switch { checked: Some(in_use()), on_checked_change: move |v| in_use.set(v) }
                        "In use only"
                    }
                    label { class: "switch-label",
                        Switch { checked: Some(hide_zero()), on_checked_change: move |v| hide_zero.set(v) }
                        "Hide zero quota"
                    }
                }
            }

            Tabs {
                value: tab,
                on_value_change: move |v| tab.set(Some(v)),
                horizontal: true,
                TabList {
                    TabTrigger { value: "matrix".to_string(), index: 0usize,
                        "Region matrix "
                        Badge { variant: BadgeVariant::Secondary, "{matrix_count}" }
                    }
                    TabTrigger { value: "flat".to_string(), index: 1usize,
                        "All quotas "
                        Badge { variant: BadgeVariant::Secondary, "{flat_count}" }
                    }
                }
                TabContent { class: "tab-panel", value: "matrix".to_string(), index: 0usize,
                    if matrix_count == 0 {
                        Empty {}
                    }
                    for s in Scope::ALL {
                        if matrix.read().iter().any(|r| r.scope == s) {
                            MatrixSection {
                                key: "{s.class()}",
                                scope: s,
                                rows: matrix.read().iter().filter(|r| r.scope == s).cloned().collect::<Vec<_>>(),
                                regions: visible_regions(),
                                sort: msort,
                            }
                        }
                    }
                }
                TabContent { class: "tab-panel", value: "flat".to_string(), index: 1usize,
                    FlatTable { rows: flat(), sort: fsort }
                }
            }
            footer { class: "foot",
                "Source: az cognitiveservices usage list · values are quota units as reported by Azure; hover a cell for detail."
            }
        }
    }
}

#[component]
fn Kpi(label: String, value: String, note: String, #[props(default)] tone: String) -> Element {
    rsx! {
        Card { "data-kind": "kpi", "data-tone": "{tone}",
            CardHeader {
                CardDescription { "{label}" }
                CardTitle {
                    span { class: "kpi-value", "{value}" }
                }
            }
            CardContent {
                span { class: "kpi-note", "{note}" }
            }
        }
    }
}

#[component]
fn Empty() -> Element {
    rsx! {
        div { class: "empty",
            div { class: "empty-glyph", "∅" }
            "No quotas match these filters."
        }
    }
}

#[component]
fn SortTh(
    label: String,
    active: bool,
    dir: Dir,
    onclick: EventHandler<()>,
    #[props(default)] class: String,
    #[props(default)] title: String,
) -> Element {
    let aria = match (active, dir) {
        (false, _) => "none",
        (true, Dir::Asc) => "ascending",
        (true, Dir::Desc) => "descending",
    };
    let arrow = match (active, dir) {
        (false, _) => "↕",
        (true, Dir::Asc) => "↑",
        (true, Dir::Desc) => "↓",
    };
    rsx! {
        th { class: "{class}", aria_sort: aria, title: "{title}",
            button {
                class: if active { "th-btn active" } else { "th-btn" },
                onclick: move |_| onclick.call(()),
                "{label}"
                span { class: "arrow", "{arrow}" }
            }
        }
    }
}

#[component]
fn MatrixSection(scope: Scope, rows: Vec<MatrixRow>, regions: Vec<String>, sort: Signal<Sort<MatrixCol>>) -> Element {
    let s = sort.read().clone();
    let is = |c: &MatrixCol| s.col == *c;
    let mut th = move |c: MatrixCol, d: Dir| sort.write().toggle(c, d);
    rsx! {
        section { class: "scope-section {scope.class()}",
            div { class: "section-head",
                div { class: "section-title",
                    span { class: "dot" }
                    h2 { "{scope.label()}" }
                    Badge { variant: BadgeVariant::Outline, "{rows.len()} rows" }
                }
                p { class: "section-blurb", "{scope.blurb()}" }
            }
            div { class: "table-wrap",
                table { class: "grid matrix",
                    thead {
                        tr {
                            SortTh { label: "Model", class: "col-model", active: is(&MatrixCol::Model), dir: s.dir, onclick: move |_| th(MatrixCol::Model, Dir::Asc) }
                            SortTh { label: "SKU", active: is(&MatrixCol::Sku), dir: s.dir, onclick: move |_| th(MatrixCol::Sku, Dir::Asc) }
                            for r in regions.iter() {
                                SortTh {
                                    key: "{r}",
                                    label: r.clone(),
                                    class: "col-region mono",
                                    title: "Sort by headroom in {r}",
                                    active: is(&MatrixCol::Region(r.clone())),
                                    dir: s.dir,
                                    onclick: {
                                        let r = r.clone();
                                        move |_| th(MatrixCol::Region(r.clone()), Dir::Desc)
                                    },
                                }
                            }
                            SortTh { label: "Best region", title: "Region with the most unused quota", active: is(&MatrixCol::Best), dir: s.dir, onclick: move |_| th(MatrixCol::Best, Dir::Desc) }
                            SortTh { label: "Offered", class: "num", title: "Regions with a nonzero limit", active: is(&MatrixCol::Offered), dir: s.dir, onclick: move |_| th(MatrixCol::Offered, Dir::Desc) }
                            SortTh { label: "Peak util", class: "num", title: "Highest utilization in any region", active: is(&MatrixCol::Peak), dir: s.dir, onclick: move |_| th(MatrixCol::Peak, Dir::Desc) }
                        }
                    }
                    tbody {
                        for row in rows {
                            MatrixRowView { key: "{row.key()}", row: row.clone(), regions: regions.clone() }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MatrixRowView(row: MatrixRow, regions: Vec<String>) -> Element {
    let best = row.best_region().map(|(_, a)| a);
    let tied: Vec<String> = row.best_regions().into_iter().map(String::from).collect();
    let unit = row.unit;
    let util = row.peak_util();
    let offered = row.offered();
    rsx! {
        tr {
            td { class: "col-model",
                div { class: "model-name", title: "{row.description}", "{row.model}" }
                div { class: "model-meta",
                    span { class: "provider", "{row.provider}" }
                    if row.pool {
                        span { class: "pool", "shared pool" }
                    }
                }
            }
            td {
                div { class: "sku", "{row.sku}" }
                div { class: "unit", title: "{unit.describe()}", "{unit.suffix()}" }
            }
            for r in regions.iter() {
                match row.cells.get(r) {
                    None => rsx! {
                        td { key: "{r}", class: "cell na", title: "Not offered in {r}", "—" }
                    },
                    Some(c) => {
                        let u = c.utilization();
                        let is_best = tied.contains(r);
                        let w = u.map(|u| (u * 100.0).min(100.0)).unwrap_or(0.0);
                        rsx! {
                            td {
                                key: "{r}",
                                class: if is_best { "cell best" } else { "cell" },
                                "data-level": level(u),
                                title: "{r}: {unit.format(c.used)} used of {unit.format(c.limit)} · {unit.format(c.available())} free ({pct(u)})",
                                if c.limit > 0.0 {
                                    div { class: "nums",
                                        span { class: "used", "{compact(c.used * unit.scale)}" }
                                        span { class: "of", " / " }
                                        span { class: "lim", "{compact(c.limit * unit.scale)}" }
                                    }
                                    div { class: "meter",
                                        div { class: "fill", style: "width: {w}%" }
                                    }
                                } else {
                                    span { class: "zero", "no quota" }
                                }
                            }
                        }
                    }
                }
            }
            td { class: "best-col",
                match best {
                    Some(a) => rsx! {
                        if tied.len() > 1 {
                            span { class: "best-region tie", title: "{tied.join(\", \")}", "any of {tied.len()}" }
                        } else {
                            span { class: "best-region mono", "{tied[0]}" }
                        }
                        span { class: "best-free", "{unit.format(a)} free" }
                    },
                    None => rsx! { span { class: "muted", "none free" } },
                }
            }
            td { class: "num mono", "{offered}/{regions.len()}" }
            td { class: "num",
                span { class: "util-pill", "data-level": level(util), "{pct(util)}" }
            }
        }
    }
}

#[component]
fn FlatTable(rows: Vec<Quota>, sort: Signal<Sort<FlatCol>>) -> Element {
    let s = sort.read().clone();
    let mut th = move |c: FlatCol, d: Dir| sort.write().toggle(c, d);
    let cols: [(FlatCol, &str, Dir, &str); 9] = [
        (FlatCol::Region, "Region", Dir::Asc, ""),
        (FlatCol::Scope, "Scope", Dir::Asc, ""),
        (FlatCol::Sku, "SKU", Dir::Asc, ""),
        (FlatCol::Provider, "Provider", Dir::Asc, ""),
        (FlatCol::Model, "Model", Dir::Asc, "col-model"),
        (FlatCol::Used, "Used", Dir::Desc, "num"),
        (FlatCol::Limit, "Limit", Dir::Desc, "num"),
        (FlatCol::Available, "Available", Dir::Desc, "num"),
        (FlatCol::Util, "Utilization", Dir::Desc, "col-util"),
    ];
    if rows.is_empty() {
        return rsx! { Empty {} };
    }
    rsx! {
        div { class: "table-wrap",
            table { class: "grid flat",
                thead {
                    tr {
                        for (c, label, d, class) in cols {
                            SortTh {
                                key: "{label}",
                                label,
                                class,
                                active: s.col == c,
                                dir: s.dir,
                                onclick: move |_| th(c, d),
                            }
                        }
                    }
                }
                tbody {
                    for q in rows {
                        tr { key: "{q.region}|{q.key()}",
                            td { class: "mono", "{q.region}" }
                            td {
                                span { class: "scope-chip {q.scope.class()}", "{q.scope.label()}" }
                            }
                            td { class: "sku", "{q.sku}" }
                            td { class: "provider", "{q.provider}" }
                            td { class: "col-model",
                                div { class: "model-name", title: "{q.description}", "{q.label()}" }
                            }
                            td { class: "num mono", title: "{q.used} raw units", "{q.unit.format(q.used)}" }
                            td { class: "num mono", title: "{q.limit} raw units · {q.unit.describe()}", "{q.unit.format(q.limit)}" }
                            td { class: "num mono", "{q.unit.format(q.available())}" }
                            td { class: "col-util",
                                div { class: "util-row", "data-level": level(q.utilization()),
                                    div { class: "meter",
                                        div { class: "fill", style: "width: {q.utilization().map(|u| (u * 100.0).min(100.0)).unwrap_or(0.0)}%" }
                                    }
                                    span { class: "util-num", "{pct(q.utilization())}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn HotItem(row: MatrixRow, onpick: EventHandler<String>) -> Element {
    let peak = row.peak_util();
    let hot: Vec<&str> = row
        .cells
        .iter()
        .filter(|(_, c)| c.utilization().is_some_and(|u| u >= 0.9))
        .map(|(r, _)| r.as_str())
        .collect();
    let where_ = if hot.len() == row.cells.len() && hot.len() > 1 {
        format!("all {} regions", hot.len())
    } else {
        hot.join(", ")
    };
    // Usage of the most-utilized region, for scale.
    let c = row
        .cells
        .values()
        .max_by(|a, b| {
            a.utilization()
                .unwrap_or(0.0)
                .total_cmp(&b.utilization().unwrap_or(0.0))
        })
        .copied();
    let search = row.model.split(" (").next().unwrap_or_default().to_string();
    rsx! {
        button {
            class: "hot-item {row.scope.class()}",
            onclick: move |_| onpick.call(search.clone()),
            div { class: "hot-top",
                span { class: "hot-model", "{row.model}" }
                span { class: "hot-pct", "{pct(peak)}" }
            }
            Progress { value: peak.map(|u| u * 100.0), max: 100.0 }
            div { class: "hot-meta",
                "{row.sku} · {where_}"
                if let Some(c) = c {
                    " · {row.unit.format(c.used)} of {row.unit.format(c.limit)}"
                }
            }
        }
    }
}
