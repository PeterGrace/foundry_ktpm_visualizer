// Guards for #7: the light theme's contrast (WCAG AA), and no dark surfaces in either OS scheme.
import { test, expect } from '@playwright/test';

// [foreground token, background token, minimum ratio]. Text needs 4.5:1, bars 3:1 against their track.
const TEXT = ['--text', '--muted', '--faint'];
const SURFACES = ['--bg', '--panel', '--bg-2'];
const PAIRS = [
  ...TEXT.flatMap(fg => SURFACES.map(bg => [fg, bg, 4.5])),
  ...['global', 'datazone', 'regional', 'account', 'ok', 'warn', 'hot'].map(a => [`--${a}`, `--${a}-bg`, 4.5]),
  ['--hot', '--bg', 4.5],      // hot-spot "100%", KPI value
  ['--panel', '--global', 4.5], // logo glyph
  ...['--ok', '--warn', '--hot', '--idle'].map(fill => [fill, '--track', 3]),
];

test('theme tokens meet WCAG AA contrast', async ({ page }) => {
  await page.goto('./');
  await expect(page.locator('[data-kind="kpi"]').first()).toBeVisible();
  const results = await page.evaluate(pairs => {
    const probe = document.createElement('div');
    document.body.append(probe);
    // Resolve a token to sRGB 0-255 via the browser (handles color-mix and var chains).
    const resolve = token => {
      probe.style.color = `var(${token})`;
      const c = getComputedStyle(probe).color;
      const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d');
      ctx.fillStyle = c;
      ctx.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
      return { rgb: [r, g, b], a, css: c };
    };
    const lum = ([r, g, b]) => {
      const ch = v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
      return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b);
    };
    const out = pairs.map(([fg, bg, min]) => {
      const f = resolve(fg), b = resolve(bg);
      const [hi, lo] = [lum(f.rgb), lum(b.rgb)].sort((x, y) => y - x);
      return { pair: `${fg} on ${bg}`, ratio: Math.round(((hi + 0.05) / (lo + 0.05)) * 100) / 100, min,
               opaque: f.a === 255 && b.a === 255, fg: f.css, bg: b.css };
    });
    probe.remove();
    return out;
  }, PAIRS);
  console.log(results.map(r => `${r.ratio.toFixed(2)} (min ${r.min})  ${r.pair}`).join('\n'));
  for (const r of results) {
    expect(r.opaque, `${r.pair} resolves to opaque colours (${r.fg}, ${r.bg})`).toBe(true);
    expect(r.ratio, `${r.pair} contrast`).toBeGreaterThanOrEqual(r.min);
  }
});

// Surfaces that were dark before #7. Relative luminance ≥ 0.6 means a light surface.
const SURFACE_SELECTORS = ['body', '[data-kind="kpi"]', '[data-kind="hotspots"]', '.hot-item', '.toolbar',
                           '.search input', '.scope-section', '.grid thead th'];

for (const colorScheme of ['dark', 'light']) {
  test(`no dark surfaces when the OS prefers ${colorScheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await page.goto('./');
    await expect(page.locator('[data-kind="kpi"]').first()).toBeVisible();
    await page.waitForFunction(() => document.getAnimations().every(a => a.playState !== 'running'));
    const found = await page.evaluate(sels => sels.map(sel => {
      const el = document.querySelector(sel);
      if (!el) return { sel, missing: true };
      // Walk up past transparent backgrounds to the colour actually painted behind the element.
      let node = el, bg;
      while (node) {
        bg = getComputedStyle(node).backgroundColor;
        if (!/rgba\(.*,\s*0\)$/.test(bg) && bg !== 'transparent') break;
        node = node.parentElement;
      }
      const [r, g, b] = (bg.match(/[\d.]+/g) || []).map(Number);
      const ch = v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
      return { sel, bg, lum: 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b) };
    }), SURFACE_SELECTORS);
    for (const f of found) {
      expect(f.missing, `${f.sel} exists`).toBeFalsy();
      expect(f.lum, `${f.sel} background ${f.bg} is light`).toBeGreaterThanOrEqual(0.6);
    }
  });
}
