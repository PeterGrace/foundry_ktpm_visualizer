// Regression test for #3: scope-pill tooltips must size to their text, stay in the
// viewport, and not be painted over by the cards below the header.
import { test, expect } from '@playwright/test';

const PILLS = ['Global', 'Data Zone', 'Regional'];
const WIDTHS = [1280, 720];

for (const width of WIDTHS) {
  for (const reducedMotion of ['no-preference', 'reduce']) {
    test.describe(`${width}px, motion ${reducedMotion}`, () => {
      test.use({ viewport: { width, height: 900 }, reducedMotion });

      for (const pill of PILLS) {
        for (const via of ['hover', 'focus']) {
          test(`${pill} tip on ${via}`, async ({ page }) => {
            await page.goto('./');
            // Not getByRole: the toolbar's scope filter buttons share these names.
            const trigger = page.locator('.legend .legend-pill').filter({ hasText: new RegExp(`^${pill}$`) });
            await expect(trigger).toHaveCount(1);
            await expect(trigger).toBeVisible();
            // Let the entrance animations finish: they decide the stacking contexts under test.
            await page.waitForFunction(() => document.getAnimations().every(a => a.playState !== 'running'));

            if (via === 'hover') await trigger.hover();
            else await trigger.focus();

            const tip = page.locator('.legend [role="tooltip"][data-state="open"]');
            await expect(tip).toHaveCount(1);
            await expect(tip).toBeVisible();
            await expect(tip).not.toBeEmpty();

            const m = await tip.evaluate(t => {
              const b = t.getBoundingClientRect();
              const covered = [];
              for (const fx of [0.1, 0.3, 0.5, 0.7, 0.9]) {
                for (const fy of [0.1, 0.3, 0.5, 0.7, 0.9]) {
                  const x = b.left + b.width * fx, y = b.top + b.height * fy;
                  const el = document.elementFromPoint(x, y);
                  if (!el || !t.contains(el)) covered.push(`${Math.round(x)},${Math.round(y)}:${el?.className}`);
                }
              }
              const de = document.documentElement;
              return { left: b.left, right: b.right, width: b.width, height: b.height,
                       vw: de.clientWidth, scrollW: de.scrollWidth, covered };
            });

            // Readable box, not a pill-width column (was 77-105px wide, 310-486px tall).
            expect(m.width, 'tip width').toBeGreaterThan(200);
            expect(m.width, 'tip width').toBeLessThanOrEqual(330);
            expect(m.height, 'tip height').toBeLessThan(200);
            // Inside the viewport, no horizontal scroll.
            expect(m.left, 'tip left edge').toBeGreaterThanOrEqual(0);
            expect(m.right, 'tip right edge').toBeLessThanOrEqual(m.vw);
            expect(m.scrollW, 'page scroll width').toBeLessThanOrEqual(m.vw);
            // Nothing painted over it.
            expect(m.covered, 'points of the tip covered by other elements').toEqual([]);
          });
        }
      }
    });
  }
}
