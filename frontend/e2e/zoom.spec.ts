// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { LARGE, writeFixtureStore, writeLargeProduct } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'zoom' });

test.describe.configure({ mode: 'serial' });

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

const zoomText = (page: Page) => page.locator('.viewer-zoom-level');
const layerBox = async (page: Page) => {
  const box = await page.locator('.viewer-layer').boundingBox();
  if (box === null) throw new Error('the picture layer is not on screen');
  return box;
};

test.describe('Zoom and navigation served by the real binary', () => {
  test('moves between the images of the listing, keeps the listing on reload and in the history', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);

    await page.goto('/image-gallery');
    await page.locator('.thumb-card').first().getByRole('link').click();
    await expect(page).toHaveURL(/\/image-viewer\?product=[0-9a-f]{32}&page=1&size=24$/);
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
    const first = new URL(page.url()).searchParams.get('product');
    await expect(page.getByText(/^Image 1 of \d+$/)).toBeVisible();
    await expect(page.getByRole('button', { name: 'Previous image' })).toBeDisabled();

    await page.getByRole('button', { name: 'Next image' }).click();
    await expect(page.getByText(/^Image 2 of \d+$/)).toBeVisible();
    const second = new URL(page.url()).searchParams.get('product');
    expect(second).not.toBe(first);
    await expect(page.getByRole('button', { name: 'Next image' })).toBeFocused();

    // Reload keeps the image and its place in the listing.
    await page.reload();
    await expect(page.getByText(/^Image 2 of \d+$/)).toBeVisible();
    expect(new URL(page.url()).searchParams.get('product')).toBe(second);
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });

    // The keyboard moves too, and the history goes back.
    await page.locator('.viewer-stage').focus();
    await page.keyboard.press('p');
    await expect(page.getByText(/^Image 1 of \d+$/)).toBeVisible();
    await page.goBack();
    await expect(page.getByText(/^Image 2 of \d+$/)).toBeVisible();
    expect(new URL(page.url()).searchParams.get('product')).toBe(second);
  });

  test('crosses a page boundary of the gallery and stays in the listing order', async ({ page, request, server }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);
    // The last image of the first page (24 per page) is followed by the first of the second.
    await page.goto('/image-gallery?page=1&size=24');
    await page.locator('.thumb-card').nth(23).getByRole('link').click();
    await expect(page.getByText(/^Image 24 of \d+$/)).toBeVisible();
    await page.getByRole('button', { name: 'Next image' }).click();
    await expect(page.getByText(/^Image 25 of \d+$/)).toBeVisible();
    expect(new URL(page.url()).searchParams.get('page')).toBe('2');
    await page.getByRole('link', { name: 'Back to the gallery' }).click();
    await expect(page).toHaveURL(/\/image-gallery\?page=2&size=24$/);
  });

  test('zooms to 100 % of the original pixels, pans, loads tiles and fits again', async ({ page, request, server }) => {
    writeFixtureStore(server.dataDir);
    writeLargeProduct(server.dataDir);
    await reindex(request, server.url);
    const list = (await (await request.get('/api/v1/products?limit=200')).json()) as {
      items: { id: string; widthPx: number | null }[];
    };
    const large = list.items.find((item) => item.widthPx === LARGE.width);
    expect(large).toBeDefined();
    if (large === undefined) return;

    await page.goto(`/image-viewer?product=${large.id}`);
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 30_000 });
    // The first-access notice of a station without an administrator pushes the page down when the
    // session answer arrives: measure the area after it, scrolled into the window for the mouse.
    await expect(page.locator('.setup-banner')).toBeVisible();
    await page.locator('.viewer-stage').scrollIntoViewIfNeeded();
    const stage = await page.locator('.viewer-stage').boundingBox();
    expect(stage).not.toBeNull();
    if (stage === null) return;

    // Fitted: the whole image inside the area, the zoom as a percentage of the original pixels.
    // The area measured inside its 1 px border.
    const fit = Math.min(1, (stage.width - 2) / LARGE.width, (stage.height - 2) / LARGE.height);
    await expect(zoomText(page)).toHaveText(`${String(Math.round(fit * 100))} %`);
    const fitted = await layerBox(page);
    expect(Math.abs(fitted.width - LARGE.width * fit)).toBeLessThan(1);
    await expect(page.getByRole('button', { name: 'Zoom out' })).toBeDisabled();

    // 100 %: one image pixel for one CSS pixel.
    const tiles = page.waitForResponse((response) => /\/tiles\/\d+\/\d+\/\d+$/.test(response.url()) && response.status() === 200, {
      timeout: 60_000,
    });
    await page.getByRole('button', { name: 'Actual size (100 %)' }).click();
    await expect(zoomText(page)).toHaveText('100 %');
    expect((await layerBox(page)).width).toBeCloseTo(LARGE.width, 0);

    // Past the preview, the tiles of the level that matches take over.
    await tiles;
    await expect
      .poll(
        () =>
          page.locator('canvas.viewer-tiles').evaluate((canvas: HTMLCanvasElement) => {
            const context = canvas.getContext('2d');
            if (context === null) return false;
            const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
            for (let i = 3; i < data.length; i += 4 * 97) if ((data[i] ?? 0) > 0) return true;
            return false;
          }),
        { timeout: 30_000 },
      )
      .toBe(true);

    // Drag pans by the distance of the pointer; the keyboard pans by a step; the image stays in the area.
    const before = await layerBox(page);
    const centre = { x: stage.x + stage.width / 2, y: stage.y + stage.height / 2 };
    await page.mouse.move(centre.x, centre.y);
    await page.mouse.down();
    await page.mouse.move(centre.x - 120, centre.y - 40, { steps: 6 });
    await page.mouse.up();
    await expect.poll(async () => Math.round((await layerBox(page)).x - before.x)).toBe(-120);
    await expect.poll(async () => Math.round((await layerBox(page)).y - before.y)).toBe(-40);
    await page.locator('.viewer-stage').focus();
    await page.keyboard.press('ArrowLeft');
    await expect.poll(async () => Math.round((await layerBox(page)).x - before.x)).toBe(-120 + 64);
    // Dragged far to the right: the image still covers the area (its left edge is not inside it).
    await page.mouse.move(centre.x, centre.y);
    await page.mouse.down();
    await page.mouse.move(centre.x + 5_000, centre.y, { steps: 3 });
    await page.mouse.up();
    await expect.poll(async () => (await layerBox(page)).x).toBeLessThanOrEqual(stage.x + 1.5);

    // The wheel zooms about the pointer; the keyboard fits again and zooms in.
    await page.mouse.move(centre.x, centre.y);
    await page.mouse.wheel(0, 400);
    await expect.poll(async () => Number.parseInt((await zoomText(page).textContent()) ?? '0', 10)).toBeLessThan(100);
    await page.locator('.viewer-stage').focus();
    await page.keyboard.press('0');
    await expect(zoomText(page)).toHaveText(`${String(Math.round(fit * 100))} %`);
    await page.keyboard.press('+');
    await expect(zoomText(page)).not.toHaveText(`${String(Math.round(fit * 100))} %`);
  });

  test('has no accessibility violation with the zoom controls and the shortcut help, in both themes', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);
    const list = (await (await request.get('/api/v1/products?limit=1')).json()) as { items: { id: string }[] };
    const id = list.items[0]?.id ?? '';
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme });
      await page.goto(`/image-viewer?product=${id}`);
      await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
      await page.getByRole('button', { name: 'Keyboard shortcuts' }).click();
      await expect(page.getByRole('region', { name: 'Keyboard shortcuts' })).toBeVisible();
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations, scheme).toEqual([]);
    }
  });
});
