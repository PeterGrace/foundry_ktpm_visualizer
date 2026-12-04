//! In-memory, per-region cache in front of Azure.
//!
//! - A success is served from memory for `ttl` (at least 60s).
//! - A per-region lock is held across the fetch, so concurrent requests share one upstream call.
//! - A failure is remembered for `ttl` after the fetch finishes, so a failing region is also
//!   asked at most once per `ttl`, however slow the fetch.
//! - On failure, a success up to `stale_for` old is served, marked stale.
//! - Nothing refreshes in the background: no requests, no Azure calls.

use std::collections::HashMap;

use bytes::Bytes;
use serde_json::json;
use time::OffsetDateTime;
use tokio::sync::Mutex;
use tokio::time::{Duration, Instant};

use crate::arm::Fetch;

/// How long a past success may stand in for a failing region.
pub const STALE_FOR: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheState {
    Hit,
    Miss,
    Stale,
}

impl CacheState {
    pub fn as_str(self) -> &'static str {
        match self {
            CacheState::Hit => "hit",
            CacheState::Miss => "miss",
            CacheState::Stale => "stale",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Served {
    /// `{"value": [...]}`, the shape the browser already parses.
    pub body: Bytes,
    pub fetched_at: OffsetDateTime,
    pub state: CacheState,
}

#[derive(Clone)]
struct Good {
    at: Instant,
    fetched_at: OffsetDateTime,
    body: Bytes,
}

#[derive(Default)]
struct Entry {
    good: Option<Good>,
    last_attempt: Option<Instant>,
    last_error: Option<String>,
}

pub struct Cache<F> {
    fetcher: F,
    ttl: Duration,
    stale_for: Duration,
    regions: HashMap<String, Mutex<Entry>>,
}

impl<F: Fetch> Cache<F> {
    pub fn new(fetcher: F, regions: &[String], ttl: Duration, stale_for: Duration) -> Self {
        let regions = regions
            .iter()
            .map(|r| (r.clone(), Mutex::new(Entry::default())))
            .collect();
        Self {
            fetcher,
            ttl,
            stale_for,
            regions,
        }
    }

    /// `None` for a region that isn't configured.
    pub async fn get(&self, region: &str) -> Option<Result<Served, String>> {
        let slot = self.regions.get(region)?;
        // Held across the fetch: concurrent callers wait here and then see the fresh entry.
        let mut entry = slot.lock().await;

        let fresh = |g: &Good| g.at.elapsed() < self.ttl;
        if let Some(good) = entry.good.as_ref().filter(|g| fresh(g)) {
            return Some(Ok(served(good, CacheState::Hit)));
        }

        let tried_recently = entry.last_attempt.is_some_and(|t| t.elapsed() < self.ttl);
        if !tried_recently {
            let result = self.fetcher.fetch(region).await;
            // Timed from completion: a slow failure still gets a full ttl of negative caching.
            entry.last_attempt = Some(Instant::now());
            match result {
                Ok(items) => {
                    let body = serde_json::to_vec(&json!({ "value": items })).expect("JSON values serialize");
                    let good = Good {
                        at: Instant::now(),
                        fetched_at: now_utc(),
                        body: Bytes::from(body),
                    };
                    entry.last_error = None;
                    let out = served(&good, CacheState::Miss);
                    entry.good = Some(good);
                    return Some(Ok(out));
                }
                Err(e) => {
                    tracing::warn!(region, error = %e, "Azure fetch failed");
                    entry.last_error = Some(e);
                }
            }
        }

        // Failed now or within the last ttl.
        if let Some(good) = entry.good.as_ref().filter(|g| g.at.elapsed() <= self.stale_for) {
            return Some(Ok(served(good, CacheState::Stale)));
        }
        Some(Err(entry
            .last_error
            .clone()
            .unwrap_or_else(|| "Azure data unavailable".into())))
    }
}

fn served(good: &Good, state: CacheState) -> Served {
    Served {
        body: good.body.clone(),
        fetched_at: good.fetched_at,
        state,
    }
}

fn now_utc() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    now.replace_nanosecond(0).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credential::BoxFuture;
    use serde_json::Value;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const TTL: Duration = Duration::from_secs(60);

    /// Counts calls; takes 1s per call (virtual time) so concurrent callers overlap, or 90s when `slow`.
    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<AtomicUsize>,
        fail: Arc<AtomicBool>,
        slow: Arc<AtomicBool>,
    }

    impl Fetch for Fake {
        fn fetch<'a>(&'a self, region: &'a str) -> BoxFuture<'a, Result<Vec<Value>, String>> {
            Box::pin(async move {
                let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
                let secs = if self.slow.load(Ordering::SeqCst) { 90 } else { 1 };
                tokio::time::sleep(Duration::from_secs(secs)).await;
                if self.fail.load(Ordering::SeqCst) {
                    Err(format!("boom {n}"))
                } else {
                    Ok(vec![json!({ "region": region, "call": n })])
                }
            })
        }
    }

    fn cache(fake: &Fake) -> Arc<Cache<Fake>> {
        Arc::new(Cache::new(
            fake.clone(),
            &["eastus".into(), "westus".into()],
            TTL,
            STALE_FOR,
        ))
    }

    fn calls(fake: &Fake) -> usize {
        fake.calls.load(Ordering::SeqCst)
    }

    async fn state(c: &Cache<Fake>, region: &str) -> Result<CacheState, String> {
        c.get(region).await.unwrap().map(|s| s.state)
    }

    #[tokio::test(start_paused = true)]
    async fn no_requests_no_azure_calls() {
        let fake = Fake::default();
        let _c = cache(&fake);
        tokio::time::advance(Duration::from_secs(3600)).await;
        assert_eq!(calls(&fake), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn serves_from_memory_within_the_ttl() {
        let fake = Fake::default();
        let c = cache(&fake);
        assert_eq!(state(&c, "eastus").await, Ok(CacheState::Miss));
        for _ in 0..20 {
            tokio::time::advance(Duration::from_secs(2)).await;
            assert_eq!(state(&c, "eastus").await, Ok(CacheState::Hit));
        }
        assert_eq!(calls(&fake), 1);
        let body: Value = serde_json::from_slice(&c.get("eastus").await.unwrap().unwrap().body).unwrap();
        assert_eq!(body["value"][0]["call"], 1);
    }

    #[tokio::test(start_paused = true)]
    async fn refetches_once_the_ttl_has_passed() {
        let fake = Fake::default();
        let c = cache(&fake);
        c.get("eastus").await.unwrap().unwrap();
        tokio::time::advance(TTL).await;
        assert_eq!(state(&c, "eastus").await, Ok(CacheState::Miss));
        assert_eq!(calls(&fake), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn regions_are_cached_separately() {
        let fake = Fake::default();
        let c = cache(&fake);
        c.get("eastus").await.unwrap().unwrap();
        c.get("westus").await.unwrap().unwrap();
        c.get("eastus").await.unwrap().unwrap();
        assert_eq!(calls(&fake), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_requests_share_one_call() {
        let fake = Fake::default();
        let c = cache(&fake);
        let tasks: Vec<_> = (0..25)
            .map(|_| {
                let c = c.clone();
                tokio::spawn(async move { state(&c, "eastus").await })
            })
            .collect();
        let mut states = Vec::new();
        for t in tasks {
            states.push(t.await.unwrap().unwrap());
        }
        assert_eq!(calls(&fake), 1);
        assert_eq!(states.iter().filter(|s| **s == CacheState::Miss).count(), 1);
        assert_eq!(states.iter().filter(|s| **s == CacheState::Hit).count(), 24);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_is_retried_at_most_once_per_ttl() {
        let fake = Fake::default();
        fake.fail.store(true, Ordering::SeqCst);
        let c = cache(&fake);
        assert_eq!(state(&c, "eastus").await, Err("boom 1".into()));
        for _ in 0..10 {
            tokio::time::advance(Duration::from_secs(5)).await;
            assert_eq!(state(&c, "eastus").await, Err("boom 1".into()));
        }
        assert_eq!(calls(&fake), 1);
        tokio::time::advance(TTL).await;
        assert_eq!(state(&c, "eastus").await, Err("boom 2".into()));
        assert_eq!(calls(&fake), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_failure_is_cached_for_a_full_ttl_after_it_finishes() {
        let fake = Fake::default();
        fake.fail.store(true, Ordering::SeqCst);
        fake.slow.store(true, Ordering::SeqCst);
        let c = cache(&fake);
        let tasks: Vec<_> = (0..5)
            .map(|_| {
                let c = c.clone();
                tokio::spawn(async move { state(&c, "eastus").await })
            })
            .collect();
        for t in tasks {
            assert_eq!(t.await.unwrap(), Err("boom 1".into()), "waiters share the slow failure");
        }
        assert_eq!(calls(&fake), 1);
        tokio::time::advance(TTL - Duration::from_secs(1)).await;
        assert_eq!(state(&c, "eastus").await, Err("boom 1".into()));
        assert_eq!(calls(&fake), 1, "no retry within a ttl of the failure finishing");
        tokio::time::advance(Duration::from_secs(2)).await;
        fake.slow.store(false, Ordering::SeqCst);
        assert_eq!(state(&c, "eastus").await, Err("boom 2".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_recent_success_is_served_stale_while_azure_fails() {
        let fake = Fake::default();
        let c = cache(&fake);
        c.get("eastus").await.unwrap().unwrap();
        fake.fail.store(true, Ordering::SeqCst);
        tokio::time::advance(TTL).await;
        let stale = c.get("eastus").await.unwrap().unwrap();
        assert_eq!(stale.state, CacheState::Stale);
        let body: Value = serde_json::from_slice(&stale.body).unwrap();
        assert_eq!(body["value"][0]["call"], 1, "the last good data");
        assert_eq!(calls(&fake), 2);
        // Still stale, not refetched, within the next ttl.
        tokio::time::advance(Duration::from_secs(30)).await;
        assert_eq!(state(&c, "eastus").await, Ok(CacheState::Stale));
        assert_eq!(calls(&fake), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn stale_data_expires_after_the_stale_window() {
        let fake = Fake::default();
        let c = cache(&fake);
        c.get("eastus").await.unwrap().unwrap();
        fake.fail.store(true, Ordering::SeqCst);
        tokio::time::advance(STALE_FOR + Duration::from_secs(1)).await;
        assert!(state(&c, "eastus").await.unwrap_err().starts_with("boom"));
    }

    #[tokio::test(start_paused = true)]
    async fn recovery_replaces_stale_data() {
        let fake = Fake::default();
        let c = cache(&fake);
        c.get("eastus").await.unwrap().unwrap();
        fake.fail.store(true, Ordering::SeqCst);
        tokio::time::advance(TTL).await;
        assert_eq!(state(&c, "eastus").await, Ok(CacheState::Stale));
        fake.fail.store(false, Ordering::SeqCst);
        tokio::time::advance(TTL).await;
        assert_eq!(state(&c, "eastus").await, Ok(CacheState::Miss));
    }

    #[tokio::test(start_paused = true)]
    async fn unknown_region_is_none_and_costs_nothing() {
        let fake = Fake::default();
        let c = cache(&fake);
        assert!(c.get("northpole").await.is_none());
        assert_eq!(calls(&fake), 0);
    }
}
