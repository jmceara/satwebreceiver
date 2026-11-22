// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';
import { writeFixtureStore } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'gallery' });

test.describe.configure({ mode: 'serial' });

test.describe('Image Gallery served by the real binary', () => {
  test('says there are no images when nothing was received', async ({ page }) => {
    await page.goto('/image-gallery');
    await expect(page.getByRole('heading', { level: 1, name: 'Image Gallery' })).toBeVisible();
    await expect(page.getByText('No images received yet')).toBeVisible();
    await expect(page.getByRole('img')).toHaveCount(0);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });

  test('lists the stored images with real thumbnails, pages on the server and keeps the page on reload', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    const reindex = await request.post('/api/v1/products/reindex', { headers: { Origin: server.url } });
    expect(reindex.status()).toBe(202);
    await expect.poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state).toBe(
      'finished',
    );

    await page.goto('/image-gallery');
    const cards = page.locator('.thumb-card');
    await expect(cards).toHaveCount(24);
    await expect(page.getByText('30 images')).toBeVisible();
    // Newest first: the last minute of the fixture leads, with its time in UTC.
    await expect(cards.first().locator('time')).toContainText('12:29');
    await expect(cards.first().locator('time')).toContainText('UTC');
    // The thumbnails are real: they are asked for again until the server has made them.
    const first = cards.first().locator('img');
    await expect
      .poll(async () => first.evaluate((image: HTMLImageElement) => image.complete && image.naturalWidth > 0), { timeout: 20_000 })
      .toBe(true);
    expect(await first.evaluate((image: HTMLImageElement) => [image.naturalWidth, image.naturalHeight])).toEqual([96, 64]);

    // The second page has the other six, and the address keeps it.
    await page.getByRole('navigation', { name: 'Pagination' }).getByRole('button', { name: 'Page 2' }).click();
    await expect(page).toHaveURL(/page=2/);
    await expect(cards).toHaveCount(6);
    await page.reload();
    await expect(page).toHaveURL(/page=2/);
    await expect(cards).toHaveCount(6);
    await expect(page.getByRole('button', { name: 'Page 2' })).toHaveAttribute('aria-current', 'page');
    await page.goBack();
    await expect(cards).toHaveCount(24);

    // A card opens the viewer route with the product identifier and the page it came from (task 090).
    await cards.first().getByRole('link').click();
    await expect(page).toHaveURL(/\/image-viewer\?product=[0-9a-f]{32}&page=1&size=24$/);
    await expect(page.getByRole('heading', { level: 1, name: 'Image Viewer' })).toBeVisible();
  });

  test('has no accessibility violation with images in the grid', async ({ page }) => {
    await page.goto('/image-gallery');
    await expect(page.locator('.thumb-card')).toHaveCount(24);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });
});
