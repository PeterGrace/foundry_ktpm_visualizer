// Regression test for #5: KPI cards lift 2px on hover, and still enter hidden
// (not at their final position) while their staggered delay runs.
import { test, expect } from '@playwright/test';

const LIFTED = 'matrix(1, 0, 0, 1, 0, -2)';

for (const reducedMotion of ['no-preference', 'reduce']) {
  test.describe(`motion ${reducedMotion}`, () => {
    test.use({ viewport: { width: 1280, height: 900 }, reducedMotion });

    test('KPI cards lift on hover', async ({ page }) => {
      await page.goto('./');
      const cards = page.locator('[data-kind="kpi"]');
      await expect(cards).toHaveCount(4);
      await page.waitForFunction(() => document.getAnimations().every(a => a.playState !== 'running'));

      for (let i = 0; i < 4; i++) {
        const card = cards.nth(i);
        await card.hover();
        // 0.2s transition with motion on; immediate when reduced.
        await expect.poll(() => card.evaluate(e => getComputedStyle(e).transform), { message: `card ${i + 1} lifted` })
          .toBe(LIFTED);
      }
    });
  });
}

test.describe('entrance', () => {
  test.use({ viewport: { width: 1280, height: 900 }, reducedMotion: 'no-preference' });

  test('KPI cards are held at the start frame during their delay', async ({ page }) => {
    // Freeze every animation at time 0, so each card is inside its delay (or at its first frame).
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Animation.enable');
    await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
    await page.goto('./');
    const cards = page.locator('[data-kind="kpi"]');
    await expect(cards).toHaveCount(4);
    const opacities = await cards.evaluateAll(els => els.map(e => getComputedStyle(e).opacity));
    expect(opacities, 'KPI card opacity at t=0').toEqual(['0', '0', '0', '0']);
  });
});
