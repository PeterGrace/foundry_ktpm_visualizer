#[allow(dead_code)] // Vendored registry components; not every variant is used.
mod components;
mod model;
mod ui;
mod view;

use dioxus::prelude::*;
use model::{Manifest, Quota};

const THEME: Asset = asset!("/assets/dx-components-theme.css");
const MAIN_CSS: Asset = asset!("/assets/main.css");
const FAVICON: &str = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'><defs><linearGradient id='g'><stop offset='0' stop-color='%23a78bfa'/><stop offset='1' stop-color='%2322d3ee'/></linearGradient></defs><rect width='32' height='32' rx='8' fill='url(%23g)'/><path d='M16 7l9 9-9 9-9-9z' fill='%230b0f19'/></svg>";

fn main() {
    dioxus::launch(App);
}

/// Loaded snapshot; `errors` lists regions that failed without sinking the rest.
#[derive(Clone, PartialEq)]
pub struct Snapshot {
    pub manifest: Manifest,
    pub quotas: Vec<Quota>,
    pub errors: Vec<String>,
    /// Oldest `X-Ktpm-Fetched-At` among the regions (live mode).
    pub fetched_at: Option<String>,
    /// `stale` if any region was stale, else `cached` if any was a cache hit.
    pub cache: Option<&'static str>,
}

/// Live-server freshness headers of one response.
#[derive(Default)]
struct Fresh {
    fetched_at: Option<String>,
    cache: Option<String>,
}

#[cfg(target_arch = "wasm32")]
async fn fetch_text(url: &str) -> Result<(String, Fresh), String> {
    let resp = gloo_net::http::Request::get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        let body = resp.text().await.unwrap_or_default();
        let body: String = body.chars().take(200).collect();
        return Err(if body.is_empty() {
            format!("HTTP {}", resp.status())
        } else {
            format!("HTTP {}: {body}", resp.status())
        });
    }
    let h = resp.headers();
    let fresh = Fresh {
        fetched_at: h.get("x-ktpm-fetched-at"),
        cache: h.get("x-ktpm-cache"),
    };
    Ok((resp.text().await.map_err(|e| e.to_string())?, fresh))
}

#[cfg(not(target_arch = "wasm32"))]
async fn fetch_text(_url: &str) -> Result<(String, Fresh), String> {
    Err("data loading is only supported in the web build".into())
}

async fn load() -> Result<Snapshot, String> {
    let (text, _) = fetch_text("./data/manifest.json")
        .await
        .map_err(|e| format!("data/manifest.json: {e}"))?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| format!("data/manifest.json: {e}"))?;
    let mut quotas = Vec::new();
    let mut errors = Vec::new();
    let mut fetched_at: Option<String> = None;
    let (mut hit, mut stale) = (false, false);
    for region in &manifest.regions {
        let file = format!("ktpm-{region}.json");
        match fetch_text(&format!("./data/{file}")).await {
            Ok((text, fresh)) => match model::parse_file(region, &text) {
                Ok(q) => {
                    quotas.extend(q);
                    // RFC 3339 UTC strings of one format sort chronologically.
                    if let Some(at) = fresh.fetched_at
                        && fetched_at.as_ref().is_none_or(|f| at < *f)
                    {
                        fetched_at = Some(at);
                    }
                    match fresh.cache.as_deref() {
                        Some("hit") => hit = true,
                        Some("stale") => stale = true,
                        _ => {}
                    }
                }
                Err(e) => errors.push(format!("{file}: {e}")),
            },
            Err(e) => errors.push(format!("{file}: {e}")),
        }
    }
    let cache = if stale {
        Some("stale")
    } else if hit {
        Some("cached")
    } else {
        None
    };
    Ok(Snapshot {
        manifest,
        quotas,
        errors,
        fetched_at,
        cache,
    })
}

/// Live mode reloads at most this often, and only while the tab is visible.
const POLL_MS: f64 = 60_000.0;

#[cfg(target_arch = "wasm32")]
fn now_ms() -> f64 {
    js_sys::Date::now()
}
#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> f64 {
    0.0
}

#[cfg(target_arch = "wasm32")]
fn tab_visible() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .is_none_or(|d| d.visibility_state() == web_sys::VisibilityState::Visible)
}

#[cfg(not(target_arch = "wasm32"))]
fn tab_visible() -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
async fn tick() {
    gloo_timers::future::TimeoutFuture::new(1_000).await;
}
#[cfg(not(target_arch = "wasm32"))]
async fn tick() {
    std::future::pending::<()>().await;
}

#[component]
fn App() -> Element {
    let mut snap = use_signal(|| None::<Snapshot>);
    let mut first_error = use_signal(|| None::<String>);
    let mut refresh_error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut last_load = use_signal(|| 0.0f64);

    // Keeps the current data on screen until new data arrives; a failed reload keeps it too.
    let mut reload = move || {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        last_load.set(now_ms());
        spawn(async move {
            match load().await {
                Ok(s) => {
                    snap.set(Some(s));
                    refresh_error.set(None);
                }
                Err(e) if snap.peek().is_some() => refresh_error.set(Some(e)),
                Err(e) => first_error.set(Some(e)),
            }
            busy.set(false);
        });
    };
    use_hook(reload);

    // A 1s tick: reload when live, visible and due. A hidden tab never reloads; on
    // becoming visible, the next tick reloads if the data is older than POLL_MS.
    use_future(move || async move {
        loop {
            tick().await;
            let live = snap.peek().as_ref().is_some_and(|s| s.manifest.live);
            if live && tab_visible() && now_ms() - *last_load.peek() >= POLL_MS {
                reload();
            }
        }
    });

    rsx! {
        document::Title { "Foundry Quota Atlas" }
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1" }
        document::Link { rel: "icon", href: FAVICON }
        document::Stylesheet { href: THEME }
        document::Stylesheet { href: MAIN_CSS }
        div { class: "app",
            match (snap.read().clone(), first_error.read().clone()) {
                (Some(s), _) => rsx! {
                    ui::Dashboard {
                        snapshot: s,
                        refreshing: busy(),
                        refresh_error: refresh_error(),
                        onrefresh: move |_| reload(),
                    }
                },
                (None, Some(e)) => rsx! { ui::LoadError { message: e } },
                (None, None) => rsx! { ui::Loading {} },
            }
        }
    }
}
