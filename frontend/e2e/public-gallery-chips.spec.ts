// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, test } from './fixtures';
import { checkBothThemes, loopRule } from './support/publicGallery';

/**
 * The chips of the public gallery (tasks 391 and 401) with as many products as it can publish, some of them with long names: they
 * wrap, none is out of sight, a name that does not fit is cut and has its whole text as a title.
 */
const LONG = (n: number) => `Synthetic product ${String(n)} ${'with a very long name '.repeat(n % 4)}`.slice(0, 64).trim();
const IDS = Array.from({ length: 32 }, (_, n) => `product-${String(n)}`);
test.use({
  serverTag: 'public-gallery-chips',
  serverConfig: {
    schemaVersion: 1,
    images: {
      enhancementRules: Object.fromEntries(IDS.map((id, n) => [id, loopRule(LONG(n), '13')])),
      publicGallery: { enabled: true, title: 'Synthetic station', products: IDS.map((id) => `rule:${id}`), maxAgeDays: 7 },
    },
  },
});

for (const width of [360, 768, 1280])
  test(`the chips wrap and stay in sight at ${String(width)} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.goto('/public');
    const chips = page.locator('.pg-chips .pg-chip');
    await expect(chips).toHaveCount(IDS.length + 1);
    const seen = await chips.evaluateAll((list) =>
      list.map((chip) => {
        const box = chip.getBoundingClientRect();
        const text = chip.querySelector('.pg-chip-text');
        return { left: box.left, right: box.right, top: Math.round(box.top), title: chip.getAttribute('title'), cut: text !== null && text.scrollWidth > text.clientWidth };
      }),
    );
    expect(new Set(seen.map(({ top }) => top)).size, 'lines of chips').toBeGreaterThan(1);
    for (const { left, right } of seen) {
      expect(left).toBeGreaterThanOrEqual(0);
      expect(right).toBeLessThanOrEqual(width);
    }
    // The widest name has 64 characters: it fits a wide screen whole.
    if (width === 360) expect(seen.filter(({ cut }) => cut).length, 'names that are cut').toBeGreaterThan(0);
    for (const { title } of seen.slice(1)) expect(title).toMatch(/^Synthetic product/);
    expect(await page.locator('.pg-chips').evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0);
    // A bar this tall goes away with the page instead of covering it.
    expect(await page.locator('.pg-filters').evaluate((element) => getComputedStyle(element).position)).not.toBe('sticky');
    // The last one can be reached and used.
    await chips.last().click();
    await expect(chips.last()).toHaveAttribute('aria-pressed', 'true');
    await checkBothThemes(page, String(width));
    await page.screenshot({ path: test.info().outputPath(`chips-${String(width)}.png`), fullPage: true });
  });
