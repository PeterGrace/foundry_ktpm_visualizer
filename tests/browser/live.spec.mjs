// Live mode (#9): the manifest says "live", so the page polls every 60s while visible,
// has a Refresh button, shows the fetch time and cache state, and keeps UI state on reload.
// Responses are faked with page.route over the fixture data; time is page.clock's.
import { test, expect } from '@playwright/test';

const T0 = new Date('2026-12-04T10:00:00Z');

/** Fakes ktpm-server's /data/. `respond(n, items)` picks the nth region response (1-based). */
async function live(page, respond = (n, items) => ({ items, cache: 'miss' })) {
  const calls = { region: 0 };
  await page.route('**/data/manifest.json', route =>
    route.fulfill({ json: { regions: ['testregion'], live: true } }));
  await page.route('**/data/ktpm-testregion.json', async route => {
    const n = ++calls.region;
    const { value } = await (await route.fetch()).json();
    const r = respond(n, value);
    if (r.status) return route.fulfill({ status: r.status, body: r.body ?? '' });
    const at = new Date(T0.getTime() + (n - 1) * 60_000).toISOString().replace('.000Z', 'Z');
    await route.fulfill({
      json: { value: r.items },
      headers: { 'x-ktpm-fetched-at': at, 'x-ktpm-cache': r.cache, 'cache-control': 'no-store' },
    });
  });
  return calls;
}

/** document.visibilityState, controlled by the test. */
async function controlVisibility(page) {
  await page.addInitScript(() => {
    window.__visible = true;
    Object.defineProperty(document, 'visibilityState', { get: () => (window.__visible ? 'visible' : 'hidden') });
    Object.defineProperty(document, 'hidden', { get: () => !window.__visible });
  });
  return v => page.evaluate(v => {
    window.__visible = v;
    document.dispatchEvent(new Event('visibilitychange'));
  }, v);
}

async function open(page) {
  await page.clock.install({ time: T0 });
  await page.goto('./');
  await expect(page.locator('[data-kind="kpi"]')).toHaveCount(4);
}

const fresh = page => page.locator('.sub .fresh');

test.use({ viewport: { width: 1280, height: 900 } });

test('freshness line shows the fetch time and cache state', async ({ page }) => {
  await live(page, (n, items) => ({ items, cache: 'hit' }));
  await open(page);
  await expect(fresh(page)).toHaveText('Live · fetched from Azure 2026-12-04T10:00:00Z (cached)');
  await expect(page.getByRole('button', { name: /Refresh/ })).toBeVisible();
});

test('stale data is labelled stale', async ({ page }) => {
  await live(page, (n, items) => ({ items, cache: 'stale' }));
  await open(page);
  await expect(fresh(page)).toHaveText(/\(stale\)$/);
});

test('polls every 60s while visible', async ({ page }) => {
  const calls = await live(page);
  await open(page);
  expect(calls.region).toBe(1);
  await page.clock.runFor(55_000);
  expect(calls.region, 'no poll before 60s').toBe(1);
  await page.clock.runFor(6_000);
  await expect.poll(() => calls.region).toBe(2);
  await expect(fresh(page)).toContainText('2026-12-04T10:01:00Z');
  await page.clock.runFor(61_000);
  await expect.poll(() => calls.region).toBe(3);
});

test('a hidden tab does not poll, and reloads on becoming visible', async ({ page }) => {
  const setVisible = await controlVisibility(page);
  const calls = await live(page);
  await open(page);
  await setVisible(false);
  await page.clock.runFor(10 * 60_000);
  expect(calls.region, 'no polls while hidden').toBe(1);
  await setVisible(true);
  await page.clock.runFor(1_500);
  await expect.poll(() => calls.region).toBe(2);
});

test('becoming visible soon after a load does not reload early', async ({ page }) => {
  const setVisible = await controlVisibility(page);
  const calls = await live(page);
  await open(page);
  await setVisible(false);
  await page.clock.runFor(20_000);
  await setVisible(true);
  await page.clock.runFor(5_000);
  expect(calls.region).toBe(1);
});

test('the Refresh button reloads now', async ({ page }) => {
  const calls = await live(page);
  await open(page);
  await page.getByRole('button', { name: /Refresh/ }).click();
  await expect.poll(() => calls.region).toBe(2);
  await expect(fresh(page)).toContainText('2026-12-04T10:01:00Z');
});

test('a reload swaps the data in and keeps search, filters and tab', async ({ page }) => {
  // The second response drops every "mini" quota.
  const calls = await live(page, (n, items) => ({
    items: n === 1 ? items : items.filter(i => !i.name.value.includes('mini')),
    cache: 'miss',
  }));
  await open(page);
  const search = page.getByRole('searchbox', { name: 'Search quotas' });
  await search.fill('gpt');
  await page.getByRole('tab', { name: /All quotas/ }).click();
  const hideZero = page.locator('.switch-label', { hasText: 'Hide zero quota' }).getByRole('switch');
  await hideZero.click();
  const rows = page.locator('.tab-panel:visible tbody tr');
  const before = await rows.count();
  expect(before, 'gpt rows before the reload').toBeGreaterThan(0);

  await page.getByRole('button', { name: /Refresh/ }).click();
  await expect.poll(() => calls.region).toBe(2);
  await expect(fresh(page)).toContainText('2026-12-04T10:01:00Z');
  await expect.poll(() => rows.count(), 'new data shown').toBeLessThan(before);
  await expect(search).toHaveValue('gpt');
  await expect(page.getByRole('tab', { name: /All quotas/ })).toHaveAttribute('aria-selected', 'true');
  await expect(hideZero).toHaveAttribute('aria-checked', 'false');
});

test('a failed reload keeps the data and state, and recovery clears the banner', async ({ page }) => {
  // Manifest request 2 fails; region request 2 (after recovery) drops every "mini" quota.
  let manifests = 0;
  const calls = await live(page, (n, items) => ({
    items: n === 1 ? items : items.filter(i => !i.name.value.includes('mini')),
    cache: 'miss',
  }));
  await page.route('**/data/manifest.json', route =>
    ++manifests === 2
      ? route.fulfill({ status: 502, body: 'upstream down' })
      : route.fulfill({ json: { regions: ['testregion'], live: true } }));
  await open(page);
  const search = page.getByRole('searchbox', { name: 'Search quotas' });
  await search.fill('gpt');
  await page.getByRole('tab', { name: /All quotas/ }).click();
  const rows = page.locator('.tab-panel:visible tbody tr');
  const before = await rows.count();
  const refresh = page.getByRole('button', { name: /Refresh/ });
  const banner = page.getByRole('alert').filter({ hasText: 'Refresh failed' });

  await refresh.click();
  await expect(banner).toContainText('data/manifest.json: HTTP 502: upstream down');
  await expect(refresh).toBeEnabled();
  expect(await rows.count(), 'old rows kept').toBe(before);
  await expect(search).toHaveValue('gpt');
  await expect(page.getByRole('tab', { name: /All quotas/ })).toHaveAttribute('aria-selected', 'true');
  expect(calls.region, 'no region requests after the manifest failed').toBe(1);

  await refresh.click();
  await expect(banner).toHaveCount(0);
  await expect.poll(() => rows.count(), 'new data after recovery').toBeLessThan(before);
  await expect(fresh(page)).toContainText('2026-12-04T10:01:00Z');
});

test('a failing region shows in the error banner', async ({ page }) => {
  await live(page, () => ({ status: 502, body: 'Azure returned 403 Forbidden: no access' }));
  await page.clock.install({ time: T0 });
  await page.goto('./');
  await expect(page.getByRole('alert')).toContainText('ktpm-testregion.json: HTTP 502: Azure returned 403 Forbidden');
});

test('static mode: no Refresh button, snapshot time, no polling', async ({ page }) => {
  let calls = 0;
  page.on('request', r => { if (r.url().endsWith('/data/ktpm-testregion.json')) calls++; });
  await open(page);
  await expect(page.locator('.sub')).toContainText('snapshot 2026-01-01T00:00Z');
  await expect(page.getByRole('button', { name: /Refresh/ })).toHaveCount(0);
  await page.clock.runFor(5 * 60_000);
  expect(calls).toBe(1);
});
