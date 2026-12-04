# Live Azure refresh: design

Issue #9. Load quota data straight from Azure instead of hand-saved `az cognitiveservices usage list` files. No more than one refresh per region per minute, and none when nobody has the page open. A refresh is one ARM request per page of results.

## Decisions

- **Server.** An axum server in `server/`, a workspace member named `ktpm-server`. It serves the built site plus the existing `/data/` contract, so the page and static hosting stay the same. The browser never holds a credential.
- **Credentials.** A chain built by hand from `azure_identity` 1.x, which has no `DefaultAzureCredential`: service principal → managed identity → developer tools (`az`/`azd`). One credential is chosen at startup from the environment and logged without secrets. `server/src/credential.rs`.
- **Upstream.** `GET {ARM}/subscriptions/{sub}/providers/Microsoft.CognitiveServices/locations/{region}/usages?api-version=2024-10-01`, with pages merged. A `nextLink` outside the ARM origin is refused, because it would get the bearer token. `server/src/arm.rs`.
- **Cache.** Per region, in memory. `server/src/cache.rs`.
  - Fresh for the TTL: 60s, which config can raise but not lower.
  - A per-region async lock is held across the fetch, so concurrent requests share one refresh.
  - Failures are remembered for the TTL too. A success up to 15 minutes old is served as `stale`; otherwise the response is 502.
  - Nothing runs in the background, so with no requests there are no calls.
- **Headers.** `X-Ktpm-Fetched-At` (RFC 3339), `X-Ktpm-Cache: hit|miss|stale`, and `Cache-Control: no-store`. `server/src/app.rs`.
- **Region names.** Each must match `^[a-z0-9]+$`, or the server refuses to start. They are interpolated into the ARM path.

## Browser

- `Manifest.live` turns live mode on. Static manifests omit it and behave as before: no polling, no Refresh button, the "snapshot" time.
- A 1s tick reloads when the data is live, `document.visibilityState` is `visible`, and the last load started at least 60s ago. So a hidden tab never reloads, and a tab that becomes visible reloads within a second if its data is due.
- The Refresh button reloads at once. The server's cache still bounds Azure calls.
- `App` keeps the last good `Snapshot` in a signal, so a reload never blanks the page. If a reload fails outright (the manifest), the old data stays and a banner says so; per-region failures use the existing banner.
- `Dashboard` takes `ReadSignal<Snapshot>`, and its data memos read it. Filters, search, sort and tab are separate signals, so they survive a reload.
- The freshness line shows the oldest region's `X-Ktpm-Fetched-At`, plus "(stale)" if any region was stale, else "(cached)" if any was a cache hit.

## Verification

- Server tests use a fake ARM on an ephemeral port and fake fetchers under `tokio::time::pause`. They cover TTL, single flight, the negative cache, the stale window, paging, origin refusal, config and credential choice.
- Browser tests in `tests/browser/live.spec.mjs` fake `/data/` with `page.route` and drive time with `page.clock`. They cover polling, visibility, Refresh, the freshness line, state kept across a reload, error banners and static mode.
- The live check against the real subscription compares per-region counts with `az`. It's run by hand; the data is not committed.

## Out of scope

Deployment and auth in front of the site, history, automatic region discovery, and more than one subscription.
