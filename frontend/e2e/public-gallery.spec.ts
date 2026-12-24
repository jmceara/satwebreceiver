// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The layout of the public gallery (task 274) against the approved mockup `docs/frontend/mockups/public-gallery.html`: the main
 * regions keep the places and the sizes of the mockup at the three sizes, within a tolerance, in both themes, without sideways
 * scroll and without accessibility violations. The answers of the public routes are fixtures given to the browser only.
 */
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

const PICTURE = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');

const PRODUCTS = [
  { selector: 'rule:fc', kind: 'rule', value: 'fc', name: 'False colour (FC)' },
  { selector: 'rule:ch13-enhanced', kind: 'rule', value: 'ch13-enhanced', name: 'Infrared ch13, enhanced' },
  { selector: 'channel:02', kind: 'channel', value: '02' },
  { selector: 'rule:ch09-enhanced', kind: 'rule', value: 'ch09-enhanced', name: 'Water vapour ch09, enhanced' },
  { selector: 'rule:l2-rrqpe', kind: 'rule', value: 'l2-rrqpe', name: 'Rainfall rate (Level 2+)' },
] as const;

async function fixtures(page: Page) {
  const now = Date.now();
  const items = Array.from({ length: 24 }, (_, index) => {
    const product = PRODUCTS[index % PRODUCTS.length] ?? PRODUCTS[0];
    return {
      id: index.toString(16).padStart(32, '0'),
      product: product.selector,
      satellite: 'goes-19',
      channel: product.kind === 'channel' ? product.value : '13',
      region: index === 6 ? 'Mesoscale 1' : 'Full Disk',
      rule: product.kind === 'rule' ? product.value : null,
      title: null,
      status: 'complete',
      time: new Date(now - (13 + index) * 60_000).toISOString(),
      widthPx: 5424,
      heightPx: 5424,
    };
  });
  await page.route('**/api/v1/public/gallery**', (route) =>
    route.fulfill({ json: { title: 'Demonstration station', maxAgeDays: 7, products: PRODUCTS, station: null } }),
  );
  await page.route('**/api/v1/public/gallery/**', (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path.endsWith('/latest')) return route.fulfill({ json: { items: items.slice(0, 5) } });
    if (path.endsWith('/products')) return route.fulfill({ json: { items, total: 48, nextCursor: 'next' } });
    return route.fulfill({ contentType: 'image/png', body: PICTURE });
  });
}

type Box = readonly [x: number, width: number, height: number];

/** Left edge, width and height of the regions of the mockup, in px. */
const MOCKUP: Readonly<Record<string, { readonly width: number; readonly height: number; readonly perRow: number; readonly boxes: Readonly<Record<string, Box>> }>> = {
  'a computer': {
    width: 1440,
    height: 900,
    perRow: 5,
    boxes: {
      '.pg-topbar': [0, 1440, 65],
      '.pg-brand-mark': [124, 38, 38],
      '.pg-hero': [100, 1240, 668],
      '.pg-hero-visual': [767, 540, 540],
      '.pg-latest': [100, 1240, 291],
      '.pg-card': [100, 235, 291],
      '.pg-chip': [100, 70, 36],
      '.pg-tile': [100, 235, 235],
    },
  },
  'a tablet': {
    width: 820,
    height: 1180,
    perRow: 3,
    boxes: {
      '.pg-topbar': [0, 820, 65],
      '.pg-hero': [0, 820, 866],
      '.pg-hero-visual': [200, 420, 420],
      '.pg-card': [24, 190, 246],
      '.pg-tile': [24, 247, 247],
    },
  },
  'a phone': {
    width: 390,
    height: 844,
    perRow: 2,
    boxes: {
      '.pg-topbar': [0, 390, 65],
      '.pg-hero-visual': [41, 308, 308],
      '.pg-card': [16, 190, 246],
      '.pg-tile': [16, 174, 174],
    },
  },
};

for (const [name, { width, height, perRow, boxes }] of Object.entries(MOCKUP)) {
  test(`${name}: the public gallery keeps the regions of the mockup`, async ({ browser, baseURL }) => {
    const context = await browser.newContext({ baseURL, viewport: { width, height }, hasTouch: width < 1000, isMobile: width < 500, reducedMotion: 'reduce' });
    const page = await context.newPage();
    await fixtures(page);
    await page.goto('/public');
    await expect(page.getByRole('heading', { level: 1, name: 'False colour (FC)' })).toBeVisible();
    expect((await page.locator('.pg-hero-actions .button-primary').boundingBox())?.height, 'height of the main button').toBe(46);
    await expect(page.locator('.pg-tile')).toHaveCount(24);
    for (const [selector, [x, boxWidth, boxHeight]] of Object.entries(boxes)) {
      const box = await page.locator(selector).first().boundingBox();
      if (box === null) throw new Error(`no ${selector}`);
      const tolerance = (value: number) => Math.max(8, value * 0.06);
      expect(Math.abs(box.x - x), `${selector}: left edge`).toBeLessThanOrEqual(8);
      expect(Math.abs(box.width - boxWidth), `${selector}: width`).toBeLessThanOrEqual(tolerance(boxWidth));
      expect(Math.abs(box.height - boxHeight), `${selector}: height`).toBeLessThanOrEqual(tolerance(boxHeight));
    }
    const tops = await page.locator('.pg-tile').evaluateAll((tiles) => tiles.map((tile) => Math.round(tile.getBoundingClientRect().top)));
    expect(tops.filter((top) => top === tops[0]), 'tiles in a row').toHaveLength(perRow);
    await expect(page.locator('.pg-badge').first()).toHaveText('FC');
    // The chips wrap; they never have a scroll area of their own (task 391).
    expect(await page.locator('.pg-chips').evaluate((chips) => chips.scrollWidth - chips.clientWidth)).toBeLessThanOrEqual(0);
    for (const theme of ['light', 'dark']) {
      await page.evaluate((value) => {
        document.documentElement.dataset['theme'] = value;
      }, theme);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 'sideways scroll').toBeLessThanOrEqual(0);
      const { violations } = await new AxeBuilder({ page }).analyze();
      expect(violations.map((violation) => `${theme} ${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).join(', ')}`)).toEqual([]);
    }
    await page.locator('.pg-tile').first().click();
    const viewer = page.getByRole('dialog', { name: 'False colour (FC)' });
    await expect(viewer).toBeVisible();
    // The tools stand under the image.
    const stage = await viewer.locator('.viewer-stage').boundingBox();
    const tools = await viewer.locator('.viewer-toolbar').boundingBox();
    expect(tools?.y ?? 0).toBeGreaterThanOrEqual((stage?.y ?? 0) + (stage?.height ?? Number.NaN) - 1);
    await context.close();
  });
}
