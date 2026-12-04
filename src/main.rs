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
}

#[cfg(target_arch = "wasm32")]
async fn fetch_text(url: &str) -> Result<String, String> {
    let resp = gloo_net::http::Request::get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    resp.text().await.map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
async fn fetch_text(_url: &str) -> Result<String, String> {
    Err("data loading is only supported in the web build".into())
}

async fn load() -> Result<Snapshot, String> {
    let text = fetch_text("./data/manifest.json")
        .await
        .map_err(|e| format!("data/manifest.json: {e}"))?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| format!("data/manifest.json: {e}"))?;
    let mut quotas = Vec::new();
    let mut errors = Vec::new();
    for region in &manifest.regions {
        let file = format!("ktpm-{region}.json");
        match fetch_text(&format!("./data/{file}")).await {
            Ok(text) => match model::parse_file(region, &text) {
                Ok(q) => quotas.extend(q),
                Err(e) => errors.push(format!("{file}: {e}")),
            },
            Err(e) => errors.push(format!("{file}: {e}")),
        }
    }
    Ok(Snapshot {
        manifest,
        quotas,
        errors,
    })
}

#[component]
fn App() -> Element {
    let data = use_resource(load);
    rsx! {
        document::Title { "Foundry Quota Atlas" }
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1" }
        document::Link { rel: "icon", href: FAVICON }
        document::Stylesheet { href: THEME }
        document::Stylesheet { href: MAIN_CSS }
        div { class: "app",
            match &*data.read() {
                None => rsx! { ui::Loading {} },
                Some(Err(e)) => rsx! { ui::LoadError { message: e.clone() } },
                Some(Ok(snap)) => rsx! { ui::Dashboard { snapshot: snap.clone() } },
            }
        }
    }
}
