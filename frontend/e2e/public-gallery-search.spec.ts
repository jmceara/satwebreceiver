// SPDX-License-Identifier: GPL-3.0-or-later

import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { checkBothThemes, RULES, SCANS, seedGallery } from './support/publicGallery';

/**
 * The search of the public gallery (tasks 393 and 401) against the real binary and synthetic scans: conditions and groups, images and
 * animations, the address, an empty result, a refusal for too many requests, and both languages.
 */
test.describe.configure({ mode: 'serial' });
test.use({
  serverTag: 'public-gallery-search',
  serverConfig: {
    schemaVersion: 1,
    images: {
      enhancedProducts: true,
      enhancementRules: { loop: RULES.loop },
      publicGallery: { enabled: true, title: 'Synthetic station', products: ['rule:loop', 'channel:2', 'channel:13', 'animation:loop'], maxAgeDays: 7 },
    },
  },
});

const count = (page: Page) => page.locator('.pg-count');
const tiles = (page: Page) => page.locator('.pg-tile');

test('finds images and animations with groups of conditions, and the address holds the search', async ({ page, request, server }) => {
  test.setTimeout(180_000);
  await seedGallery(request, server, ['loop']);
  await page.goto('/public');
  await expect(tiles(page)).toHaveCount(3 * SCANS);

  await page.getByRole('button', { name: 'Filters', exact: true }).click();
  await page.getByRole('button', { name: 'Add condition' }).click();
  const conditions = page.locator('.pg-cond');
  await conditions.nth(0).getByLabel('Field').selectOption({ label: 'Satellite' });
  await conditions.nth(0).getByLabel('Value').fill('goes-19');
  await page.getByRole('button', { name: 'Add group' }).click();
  const group = page.locator('.pg-subgroup');
  await group.getByRole('button', { name: 'Add condition' }).click();
  await group.getByRole('button', { name: 'Add condition' }).click();
  // The first is an animation, or the second is the raw channel 2.
  await conditions.nth(1).getByLabel('Field').selectOption({ label: 'Type' });
  await conditions.nth(1).getByLabel('Value').selectOption({ label: 'Animation' });
  await conditions.nth(2).getByLabel('Field').selectOption({ label: 'Product' });
  await conditions.nth(2).getByLabel('Value').selectOption({ label: 'Channel 2' });
  await page.getByRole('button', { name: 'Apply filters' }).click();
  await expect(tiles(page)).toHaveCount(SCANS);
  await expect(page.locator('.pg-anims-results').getByRole('article')).toHaveCount(1);
  await expect(page.locator('.pg-search-summary')).toHaveText('Showing: Satellite is goes-19 and (Type is Animation or Product is Channel 2)');
  await checkBothThemes(page, 'builder open');

  await page.reload();
  await expect(tiles(page)).toHaveCount(SCANS);
  await page.goto('/public?q=zz');
  await expect(page.getByText('No image matches these filters.')).toBeVisible();
  await page.goBack();
  await expect(tiles(page)).toHaveCount(SCANS);

  // Without the group only the satellite is left: everything is found, the animation too.
  await page.getByRole('button', { name: 'Remove group' }).click();
  await page.getByRole('button', { name: 'Apply filters' }).click();
  await expect(tiles(page)).toHaveCount(3 * SCANS);
  await page.getByRole('button', { name: 'Clear all' }).click();
  await expect(page.locator('.pg-search-summary')).toHaveCount(0);
  await expect(count(page)).toHaveText(`${String(3 * SCANS)} images`);
  expect(new URL(page.url()).search).toBe('');
});

test('asks for a complete condition, and says so when too many searches were made', async ({ page }) => {
  await page.goto('/public');
  await page.getByRole('button', { name: 'Filters', exact: true }).click();
  await page.getByRole('button', { name: 'Add condition' }).click();
  await page.getByRole('button', { name: 'Apply filters' }).click();
  await expect(page.getByText('Complete or fix the highlighted conditions.')).toBeVisible();
  await page.locator('.pg-cond').getByLabel('Value').selectOption({ index: 1 });
  // A refusal without the code of the station: the guard of the suite takes that one for a real refusal.
  await page.route('**/api/v1/public/gallery/search', (route) => route.fulfill({ status: 429, body: '' }));
  await page.getByRole('button', { name: 'Apply filters' }).click();
  await expect(page.getByText('Too many requests were sent at once. Wait a moment and try again.')).toBeVisible();
  await checkBothThemes(page, 'refused');
  await page.unroute('**/api/v1/public/gallery/search');
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(tiles(page).first()).toBeVisible();
});

test('the builder fits a phone and speaks Portuguese', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await page.goto('/public');
  await page.getByRole('button', { name: 'PT', exact: true }).click();
  await page.getByRole('button', { name: 'Filtros', exact: true }).click();
  await page.locator('.pg-builder .pg-group-actions button').first().click();
  await page.locator('.pg-builder .pg-group-actions button').nth(1).click();
  await expect(page.locator('.pg-subgroup')).toBeVisible();
  await checkBothThemes(page, 'phone, pt-BR');
  await page.screenshot({ path: test.info().outputPath('search-phone.png'), fullPage: true });
});
