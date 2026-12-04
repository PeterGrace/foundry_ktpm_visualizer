//! HTTP routes: the browser's `/data/` contract, served live, plus the built site.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use time::format_description::well_known::Rfc3339;
use tower_http::services::ServeDir;

use crate::arm::Fetch;
use crate::cache::Cache;

pub struct AppState<F> {
    pub cache: Cache<F>,
    pub regions: Vec<String>,
}

pub fn router<F: Fetch>(state: Arc<AppState<F>>, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/data/manifest.json", get(manifest::<F>))
        .route("/data/{file}", get(region::<F>))
        .with_state(state);
    match static_dir {
        Some(dir) => api.fallback_service(ServeDir::new(dir)),
        None => api,
    }
}

fn no_store(mut resp: Response) -> Response {
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

async fn manifest<F: Fetch>(State(state): State<Arc<AppState<F>>>) -> Response {
    no_store(Json(json!({ "regions": state.regions, "live": true })).into_response())
}

async fn region<F: Fetch>(State(state): State<Arc<AppState<F>>>, Path(file): Path<String>) -> Response {
    let Some(region) = file.strip_prefix("ktpm-").and_then(|f| f.strip_suffix(".json")) else {
        return no_store((StatusCode::NOT_FOUND, "not found").into_response());
    };
    match state.cache.get(region).await {
        None => no_store((StatusCode::NOT_FOUND, format!("region {region:?} is not configured")).into_response()),
        Some(Err(e)) => no_store((StatusCode::BAD_GATEWAY, e).into_response()),
        Some(Ok(served)) => {
            let fetched_at = served.fetched_at.format(&Rfc3339).unwrap_or_default();
            let mut resp = ([(header::CONTENT_TYPE, "application/json")], served.body).into_response();
            let h = resp.headers_mut();
            if let Ok(v) = HeaderValue::from_str(&fetched_at) {
                h.insert("x-ktpm-fetched-at", v);
            }
            h.insert("x-ktpm-cache", HeaderValue::from_static(served.state.as_str()));
            no_store(resp)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::STALE_FOR;
    use crate::credential::BoxFuture;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use serde_json::Value;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tower::ServiceExt;

    #[derive(Default)]
    struct Fake {
        calls: AtomicUsize,
    }
    impl Fetch for Fake {
        fn fetch<'a>(&'a self, region: &'a str) -> BoxFuture<'a, Result<Vec<Value>, String>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if region == "westus" {
                    Err("Azure returned 403 Forbidden: no access".into())
                } else {
                    Ok(vec![
                        json!({ "name": { "value": "OpenAI.Standard.gpt-4o" }, "currentValue": 1, "limit": 2 }),
                    ])
                }
            })
        }
    }

    fn app() -> Router {
        let regions = vec!["eastus".to_owned(), "westus".to_owned()];
        let cache = Cache::new(Fake::default(), &regions, Duration::from_secs(60), STALE_FOR);
        router(Arc::new(AppState { cache, regions }), None)
    }

    async fn call(app: &Router, path: &str) -> (StatusCode, axum::http::HeaderMap, String) {
        let resp = app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (parts, body) = resp.into_parts();
        let body = String::from_utf8(to_bytes(body, 1 << 20).await.unwrap().to_vec()).unwrap();
        (parts.status, parts.headers, body)
    }

    #[tokio::test]
    async fn manifest_lists_regions_and_is_live() {
        let (status, headers, body) = call(&app(), "/data/manifest.json").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["cache-control"], "no-store");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v, json!({ "regions": ["eastus", "westus"], "live": true }));
    }

    #[tokio::test]
    async fn region_is_served_with_freshness_headers() {
        let app = app();
        let (status, headers, body) = call(&app, "/data/ktpm-eastus.json").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "application/json");
        assert_eq!(headers["x-ktpm-cache"], "miss");
        assert_eq!(headers["cache-control"], "no-store");
        let at = headers["x-ktpm-fetched-at"].to_str().unwrap();
        assert!(time::OffsetDateTime::parse(at, &Rfc3339).is_ok(), "{at}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["value"][0]["limit"], 2);
        let (_, headers, _) = call(&app, "/data/ktpm-eastus.json").await;
        assert_eq!(headers["x-ktpm-cache"], "hit");
    }

    #[tokio::test]
    async fn azure_failure_is_a_bad_gateway() {
        let (status, _, body) = call(&app(), "/data/ktpm-westus.json").await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(body.contains("403"), "{body}");
    }

    #[tokio::test]
    async fn unknown_regions_and_files_are_not_found() {
        let app = app();
        for path in ["/data/ktpm-northpole.json", "/data/other.json", "/data/ktpm-eastus.txt"] {
            assert_eq!(call(&app, path).await.0, StatusCode::NOT_FOUND, "{path}");
        }
    }
}
