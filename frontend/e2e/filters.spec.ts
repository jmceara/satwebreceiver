// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext } from '@playwright/test';

import { expect, test } from './fixtures';
import { ORGANIZED, writeOrganizedStore } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'filters' });

test.describe.configure({ mode: 'serial' });

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

test.describe('Filters and organization served by the real binary', () => {
  test('filters by two criteria, opens an image, goes to the next one and returns to the same filtered page', async ({
    page,
    request,
    server,
  }) => {
    writeOrganizedStore(server.dataDir);
    await reindex(request, server.url);

    await page.goto('/image-gallery');
    const cards = page.locator('.thumb-card');
    await expect(cards).toHaveCount(ORGANIZED.length);
    // The values of the filter bar come from the index.
    await page.locator('.filter-summary', { hasText: 'Satellite' }).click();
    const satellite = page.getByRole('group', { name: 'Satellite' });
    await expect(satellite.getByRole('checkbox', { name: /goes-19/ })).toBeVisible();
    await expect(satellite.getByRole('checkbox', { name: /goes-18/ })).toBeVisible();

    // Two criteria: satellite goes-19 and channel C13.
    await satellite.getByRole('checkbox', { name: /goes-19/ }).click();
    await page.locator('.filter-summary', { hasText: 'Channel' }).click();
    await page.getByRole('group', { name: 'Channel' }).getByRole('checkbox', { name: /C13/ }).click();
    await expect(page).toHaveURL(/satellite=goes-19/);
    await expect(page).toHaveURL(/channel=C13/);
    await expect(page.getByText('4 images match the filters')).toBeVisible();
    await expect(cards).toHaveCount(4);

    // Open an image, move to the next one, and come back to the same filtered view.
    const filteredAddress = new URL(page.url()).search;
    await cards.first().getByRole('link').click();
    await expect(page).toHaveURL(/\/image-viewer\?product=[0-9a-f]{32}&page=1&size=24&satellite=goes-19&channel=C13/);
    await expect(page.getByText('Image 1 of 4')).toBeVisible();
    await page.getByRole('button', { name: 'Next image' }).click();
    await expect(page.getByText('Image 2 of 4')).toBeVisible();
    await page.getByRole('link', { name: 'Back to the gallery' }).click();
    await expect(page).toHaveURL(`/image-gallery${filteredAddress}`);
    await expect(cards).toHaveCount(4);
    await expect(page.getByText('4 images match the filters')).toBeVisible();
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
    // The dark theme, and the panel opened on a narrow screen, have the same contrast and labels.
    await page.emulateMedia({ colorScheme: 'dark' });
    expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
    await page.setViewportSize({ width: 390, height: 800 });
    await page.getByRole('button', { name: /^Filters \(2\)$/ }).click();
    await page.locator('.filter-summary', { hasText: 'Region' }).click();
    await expect(page.getByRole('group', { name: 'Region' })).toBeVisible();
    expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  });

  test('keeps the view in the address: reload, back and a copied address show the same images', async ({ page, request, server }) => {
    writeOrganizedStore(server.dataDir);
    await reindex(request, server.url);

    await page.goto('/image-gallery?satellite=goes-18&from=2026-11-13&to=2026-11-13&timeFrom=08:00&timeTo=10:00');
    const cards = page.locator('.thumb-card');
    // goes-18 on the 13th between 08:00 and 10:00 UTC: the two images of 09:00 and 09:10.
    await expect(cards).toHaveCount(2);
    await expect(page.getByText('2 images match the filters')).toBeVisible();
    await expect(page.getByRole('list', { name: 'Active filters' }).getByText('From 08:00 UTC each day')).toBeVisible();
    await page.reload();
    await expect(cards).toHaveCount(2);
    // Clear the filters, then back: the previous view returns.
    await page.getByRole('button', { name: 'Clear all' }).click();
    await expect(cards).toHaveCount(ORGANIZED.length);
    await page.goBack();
    await expect(cards).toHaveCount(2);
    // A channel that no image has is an empty result, not an error and not "no images received".
    await page.goto('/image-gallery?channel=C99');
    await expect(page.getByText('No images match the filters')).toBeVisible();
    await expect(page.getByText('No images received yet')).toHaveCount(0);
    await page.getByRole('button', { name: 'Clear all filters' }).click();
    await expect(cards).toHaveCount(ORGANIZED.length);
  });

  test('sorts and groups on the server, remembers the choice and shows the groups with their counts', async ({
    page,
    request,
    server,
  }) => {
    writeOrganizedStore(server.dataDir);
    await reindex(request, server.url);

    await page.goto('/image-gallery');
    const cards = page.locator('.thumb-card');
    await expect(cards).toHaveCount(ORGANIZED.length);
    await page.getByLabel('Group by').selectOption('satellite');
    await expect(page).toHaveURL(/group=satellite/);
    const headings = page.locator('.group-heading');
    await expect(headings).toHaveCount(2);
    await expect(headings.nth(0)).toContainText('goes-18');
    await expect(headings.nth(0)).toContainText('3 images');
    await expect(headings.nth(1)).toContainText('goes-19');
    await expect(headings.nth(1)).toContainText('6 images');

    // Oldest first inside the groups: the first image of goes-18 is that of 09:00 on the 13th.
    await page.getByLabel('Order').selectOption('asc');
    await expect(cards.first().locator('time')).toContainText('09:00');

    // The choice is remembered by the browser; the filters are not.
    await page.goto('/image-gallery?channel=C02');
    await expect(page.getByLabel('Group by')).toHaveValue('satellite');
    await expect(page.getByLabel('Order')).toHaveValue('asc');
    await page.goto('/image-gallery');
    await expect(page.getByLabel('Group by')).toHaveValue('satellite');
    await expect(page.getByRole('list', { name: 'Active filters' })).toHaveCount(0);
    await expect(cards).toHaveCount(ORGANIZED.length);

    // Back to no grouping and the newest first.
    await page.getByLabel('Group by').selectOption('none');
    await page.getByLabel('Order').selectOption('desc');
    await expect(cards.first().locator('time')).toContainText('15:00');
  });
});
