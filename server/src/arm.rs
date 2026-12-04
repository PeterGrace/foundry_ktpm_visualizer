//! Azure Resource Manager: Cognitive Services usages for one region.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::credential::{BoxFuture, TokenSource};

pub const ARM_ENDPOINT: &str = "https://management.azure.com/";
pub const API_VERSION: &str = "2024-10-01";
/// Guard against a nextLink loop.
const MAX_PAGES: usize = 50;

/// Fetches a region's usages; the cache's seam for tests.
pub trait Fetch: Send + Sync + 'static {
    fn fetch<'a>(&'a self, region: &'a str) -> BoxFuture<'a, Result<Vec<Value>, String>>;
}

pub struct Arm {
    http: reqwest::Client,
    base: Url,
    subscription_id: String,
    tokens: Arc<dyn TokenSource>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    value: Vec<Value>,
    #[serde(rename = "nextLink")]
    next_link: Option<String>,
}

impl Arm {
    /// `base` is the ARM origin, e.g. [`ARM_ENDPOINT`]; it must end with `/`.
    pub fn new(base: Url, subscription_id: String, tokens: Arc<dyn TokenSource>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client with static configuration");
        Self {
            http,
            base,
            subscription_id,
            tokens,
        }
    }

    fn first_page(&self, region: &str) -> Result<Url, String> {
        let mut url = self
            .base
            .join(&format!(
                "subscriptions/{}/providers/Microsoft.CognitiveServices/locations/{region}/usages",
                self.subscription_id
            ))
            .map_err(|e| format!("usages URL: {e}"))?;
        url.query_pairs_mut().append_pair("api-version", API_VERSION);
        Ok(url)
    }

    /// All usages for `region`, following `nextLink` only within the ARM origin,
    /// so the bearer token never goes anywhere else.
    pub async fn usages(&self, region: &str) -> Result<Vec<Value>, String> {
        let token = self.tokens.token().await?;
        let mut url = self.first_page(region)?;
        let mut items = Vec::new();
        for _ in 0..MAX_PAGES {
            let resp = self
                .http
                .get(url.clone())
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|e| format!("Azure request failed: {e}"))?;
            let status = resp.status();
            let body = resp.text().await.map_err(|e| format!("Azure response: {e}"))?;
            if !status.is_success() {
                let snippet: String = body.chars().take(300).collect();
                return Err(format!("Azure returned {status}: {snippet}"));
            }
            let page: Page =
                serde_json::from_str(&body).map_err(|e| format!("Azure response is not usages JSON: {e}"))?;
            items.extend(page.value);
            match page.next_link.filter(|l| !l.is_empty()) {
                None => return Ok(items),
                Some(link) => {
                    let next = Url::parse(&link).map_err(|e| format!("nextLink {link:?}: {e}"))?;
                    if next.origin() != self.base.origin() {
                        return Err(format!(
                            "refusing nextLink outside {}: {link}",
                            self.base.origin().ascii_serialization()
                        ));
                    }
                    url = next;
                }
            }
        }
        Err(format!("more than {MAX_PAGES} pages of usages"))
    }
}

impl Fetch for Arm {
    fn fetch<'a>(&'a self, region: &'a str) -> BoxFuture<'a, Result<Vec<Value>, String>> {
        Box::pin(self.usages(region))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::{Query, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::get;
    use axum::{Json, Router};
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct FixedToken;
    impl TokenSource for FixedToken {
        fn token(&self) -> BoxFuture<'_, Result<String, String>> {
            Box::pin(async { Ok("test-token".to_owned()) })
        }
    }

    /// One upstream request: region, query, Authorization header.
    type Call = (String, HashMap<String, String>, Option<String>);

    #[derive(Clone, Default)]
    struct Seen(Arc<Mutex<Vec<Call>>>);

    /// A fake ARM. `next` decides each page's nextLink from the page number.
    async fn fake_arm(next: fn(&str, u32) -> Option<String>, status: StatusCode) -> (Url, Seen) {
        let seen = Seen::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/subscriptions/{sub}/providers/Microsoft.CognitiveServices/locations/{region}/usages",
                get(
                    move |State((seen, base)): State<(Seen, String)>,
                          axum::extract::Path((_sub, region)): axum::extract::Path<(String, String)>,
                          Query(q): Query<HashMap<String, String>>,
                          headers: HeaderMap| async move {
                        let auth = headers.get("authorization").map(|v| v.to_str().unwrap().to_owned());
                        seen.0.lock().unwrap().push((region.clone(), q.clone(), auth));
                        if status != StatusCode::OK {
                            return (status, "throttled").into_response();
                        }
                        let page: u32 = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
                        let mut body = json!({ "value": [{ "name": { "value": format!("{region}-p{page}") } }] });
                        if let Some(link) = next(&base, page) {
                            body["nextLink"] = json!(link);
                        }
                        Json(body).into_response()
                    },
                ),
            )
            .with_state((seen.clone(), base.clone()));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (Url::parse(&base).unwrap(), seen)
    }

    fn arm(base: Url) -> Arm {
        Arm::new(
            base,
            "00000000-0000-0000-0000-000000000000".into(),
            Arc::new(FixedToken),
        )
    }

    fn names(items: &[Value]) -> Vec<&str> {
        items.iter().map(|v| v["name"]["value"].as_str().unwrap()).collect()
    }

    #[tokio::test]
    async fn sends_bearer_token_and_api_version() {
        let (base, seen) = fake_arm(|_, _| None, StatusCode::OK).await;
        let items = arm(base).usages("eastus").await.unwrap();
        assert_eq!(names(&items), ["eastus-p1"]);
        let calls = seen.0.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "eastus");
        assert_eq!(calls[0].1.get("api-version").map(String::as_str), Some(API_VERSION));
        assert_eq!(calls[0].2.as_deref(), Some("Bearer test-token"));
    }

    #[tokio::test]
    async fn merges_pages_within_the_origin() {
        fn next(base: &str, page: u32) -> Option<String> {
            (page < 3).then(|| {
                format!(
                    "{base}subscriptions/x/providers/Microsoft.CognitiveServices/locations/eastus/usages?api-version={API_VERSION}&page={}",
                    page + 1
                )
            })
        }
        let (base, seen) = fake_arm(next, StatusCode::OK).await;
        let items = arm(base).usages("eastus").await.unwrap();
        assert_eq!(names(&items), ["eastus-p1", "eastus-p2", "eastus-p3"]);
        assert_eq!(seen.0.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn refuses_a_next_link_to_another_origin() {
        fn next(_: &str, page: u32) -> Option<String> {
            (page == 1).then(|| "https://attacker.example/collect?page=2".to_owned())
        }
        let (base, seen) = fake_arm(next, StatusCode::OK).await;
        let err = arm(base).usages("eastus").await.unwrap_err();
        assert!(err.contains("refusing nextLink"), "{err}");
        assert_eq!(seen.0.lock().unwrap().len(), 1, "only the first page was requested");
    }

    #[tokio::test]
    async fn non_success_status_is_an_error() {
        let (base, _) = fake_arm(|_, _| None, StatusCode::TOO_MANY_REQUESTS).await;
        let err = arm(base).usages("eastus").await.unwrap_err();
        assert!(err.contains("429") && err.contains("throttled"), "{err}");
    }
}
