// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext } from '@playwright/test';

import { expect, test } from './fixtures';
import { writeEightBitProduct, writeFixtureStore, writeLevelTwoProduct, writeRelayedProduct } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'viewer' });

test.describe.configure({ mode: 'serial' });

const UNKNOWN = '0'.repeat(32);

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

const sha256 = (file: string): string => createHash('sha256').update(readFileSync(file)).digest('hex');

test.describe('Image Viewer served by the real binary', () => {
  test('says an unknown product was not found and leads back to the gallery', async ({ page }) => {
    await page.goto(`/image-viewer?product=${UNKNOWN}&page=1&size=48`);
    await expect(page.getByRole('heading', { level: 1, name: 'Image Viewer' })).toBeVisible();
    await expect(page.getByText('Image not found')).toBeVisible();
    await expect(page.getByRole('img', { name: /goes/ })).toHaveCount(0);
    await page.getByRole('link', { name: 'Go to the gallery' }).click();
    await expect(page).toHaveURL(/\/image-gallery\?page=1&size=48$/);
    // An address with no valid identifier does not even ask the server.
    await page.goto('/image-viewer?product=..%2F..%2Fetc');
    await expect(page.getByText('Image not found')).toBeVisible();
  });

  test('opens an image from the gallery, fits it, shows it in full screen and returns to the same page', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);

    await page.goto('/image-gallery?page=2&size=24');
    const cards = page.locator('.thumb-card');
    await expect(cards.first()).toBeVisible();
    const onSecondPage = await cards.count();
    await cards.first().getByRole('link').click();
    await expect(page).toHaveURL(/\/image-viewer\?product=[0-9a-f]{32}&page=2&size=24$/);

    // The picture is the preview of the real stored image (task 219), at its own size for an image this small.
    const image = page.locator('.viewer-image');
    await expect(image).toBeVisible({ timeout: 20_000 });
    await expect
      .poll(async () => image.evaluate((element: HTMLImageElement) => element.complete && element.naturalWidth > 0))
      .toBe(true);
    expect(await image.evaluate((element: HTMLImageElement) => [element.naturalWidth, element.naturalHeight])).toEqual([96, 64]);
    await expect(image).toHaveAccessibleName(/GOES-19.*C13.*Full Disk.*UTC/i);

    // The product information shows the indexed values, the zone and what is shown.
    await expect(page.getByRole('heading', { name: 'Product information' })).toBeVisible();
    await expect(page.locator('.viewer-fact', { hasText: /^Channel/ }).locator('dd')).toHaveText('C13');
    await expect(page.locator('.viewer-fact', { hasText: 'Date and time' }).locator('dd')).toContainText('UTC');
    await expect(page.locator('.viewer-fact', { hasText: 'Dimensions' }).locator('dd')).toContainText('96 × 64 px');
    await expect(page.locator('.viewer-fact', { hasText: 'Bit depth' }).locator('dd')).toContainText('16 bit');
    await expect(page.locator('.viewer-fact', { hasText: 'Shown as' }).locator('dd')).toContainText('Preview, a reduced copy (JPEG)');

    // Fit to the area: inside the stage, nothing cropped, the proportion of the image kept.
    const stage = await page.locator('.viewer-stage').boundingBox();
    const box = await image.boundingBox();
    expect(stage).not.toBeNull();
    expect(box).not.toBeNull();
    if (stage === null || box === null) return;
    expect(box.width).toBeLessThanOrEqual(stage.width + 0.5);
    expect(box.height).toBeLessThanOrEqual(stage.height + 0.5);
    expect(box.width / box.height).toBeCloseTo(96 / 64, 1);

    // Full screen with the button; the keyboard leaves it and focus returns to the button.
    await page.getByRole('button', { name: 'Full screen' }).click();
    const leave = page.getByRole('button', { name: 'Exit full screen' });
    await expect(leave).toBeFocused();
    const native = await page.evaluate(() => document.fullscreenElement !== null);
    if (!native) await expect(page.getByRole('dialog', { name: 'Image viewer' })).toBeVisible();
    const filled = await page.locator('.viewer').boundingBox();
    const viewport = page.viewportSize();
    expect(filled).not.toBeNull();
    if (filled !== null && viewport !== null) {
      expect(filled.width).toBeGreaterThanOrEqual(viewport.width - 1);
      expect(filled.height).toBeGreaterThanOrEqual(viewport.height - 1);
    }
    await page.keyboard.press('f');
    await expect(page.getByRole('button', { name: 'Full screen' })).toBeFocused();
    await expect.poll(() => page.evaluate(() => document.fullscreenElement === null)).toBe(true);
    await expect(page.getByRole('dialog')).toHaveCount(0);

    // The expanded form (a browser without full screen) is left with Escape.
    await page.evaluate(() => {
      Object.defineProperty(document, 'fullscreenEnabled', { value: false, configurable: true });
    });
    await page.getByRole('button', { name: 'Full screen' }).click();
    await expect(page.getByRole('dialog', { name: 'Image viewer' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Full screen' })).toBeFocused();

    // The way back keeps the page of the gallery.
    await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: 'Image Gallery' }).click();
    await expect(page).toHaveURL(/\/image-gallery\?page=2&size=24$/);
    await expect(cards).toHaveCount(onSecondPage);
  });

  test('states the channel and that the image is a single channel, and shows the colour product as Available', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    writeLevelTwoProduct(server.dataDir);
    await reindex(request, server.url);
    const list = (await (await request.get('/api/v1/products?limit=200')).json()) as {
      items: { id: string; channel: string | null; widthPx: number | null }[];
    };
    const withChannel = list.items.find((item) => item.channel === 'C13');
    // A record that still says `image.channel=N/A` has no channel in the index.
    const withoutChannel = list.items.find((item) => item.widthPx === 110);
    expect(withChannel).toBeDefined();
    expect(withoutChannel).toBeDefined();
    expect(withoutChannel?.channel).toBeNull();
    if (withChannel === undefined || withoutChannel === undefined) return;

    await page.goto(`/image-viewer?product=${withChannel.id}`);
    await expect(page.locator('.viewer-fact', { hasText: /^Channel/ }).locator('dd')).toHaveText('C13');
    await expect(page.locator('.viewer-fact', { hasText: 'Kind of image' }).locator('dd')).toContainText(
      'A single channel, shown in greyscale. It is not a colour product.',
    );
    const colour = page.locator('.viewer-fact', { hasText: 'Colour product (FC)' }).locator('dd');
    await expect(colour).toContainText('Available');
    await expect(colour).toContainText('channels 02 and 13');

    await page.goto(`/image-viewer?product=${withoutChannel.id}`);
    await expect(page.getByRole('heading', { name: 'Product information' })).toBeVisible();
    await expect(page.locator('.viewer-fact', { hasText: /^Channel/ }).locator('dd')).not.toContainText('N/A');
    await expect(page.locator('.viewer-fact', { hasText: 'Kind of image' }).locator('dd')).toContainText('No ABI channel');
    await expect(page.locator('.viewer-fact', { hasText: 'Colour product (FC)' }).locator('dd')).toContainText('Available');

    // The catalog lists the colour product as Not Implemented, with no image count.
    await page.goto('/product-catalog');
    const card = page.locator('.catalog-item', { has: page.getByRole('heading', { name: 'False colour (FC)' }) });
    await expect(card).toContainText('Available');
    await expect(card).toContainText('Channels 02 and 13');
    await expect(card).not.toContainText('Images stored');
  });

  test('lists a GOES-18 image relayed through the GOES-19 reception under GOES-18 and says how it was received (task 243)', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    writeRelayedProduct(server.dataDir);
    await reindex(request, server.url);

    // The satellite filter of the gallery offers both satellites.
    await page.goto('/image-gallery');
    await page.locator('.filter-summary', { hasText: 'Satellite' }).click();
    const satellite = page.getByRole('group', { name: 'Satellite' });
    await expect(satellite.getByRole('checkbox', { name: /goes-18/ })).toBeVisible();
    await expect(satellite.getByRole('checkbox', { name: /goes-19/ })).toBeVisible();

    // Filtered, the relayed image is the only card and says it was relayed.
    await page.goto('/image-gallery?satellite=goes-18');
    const cards = page.locator('.thumb-card');
    await expect(cards).toHaveCount(1);
    await expect(cards.first().locator('.thumb-title')).toContainText('goes-18');
    await expect(cards.first()).toContainText('Relayed via goes-19');

    // The viewer states the honest origin: an image of GOES-18, received through GOES-19.
    await cards.first().getByRole('link').click();
    await expect(page.getByRole('heading', { name: 'Product information' })).toBeVisible();
    await expect(page.locator('.viewer-fact', { hasText: /^Satellite/ }).locator('dd')).toHaveText('goes-18');
    const through = page.locator('.viewer-fact', { hasText: 'Received through' }).locator('dd');
    await expect(through).toContainText('goes-19');
    await expect(through).toContainText('the image is of goes-18');

    // An image of the receiving satellite carries no such line.
    await page.goto('/image-gallery?satellite=goes-19');
    await expect(page.locator('.thumb-card').first()).toBeVisible();
    await expect(page.getByText(/Relayed via/)).toHaveCount(0);
  });

  test('serves a stored original unchanged, a rendition labelled, and never modifies a file', async ({
    request,
    server,
  }) => {
    const file = writeEightBitProduct(server.dataDir);
    await reindex(request, server.url);
    const before = sha256(file);
    const list = (await (await request.get('/api/v1/products?limit=200')).json()) as {
      items: { id: string; bitDepth: number | null; widthPx: number | null }[];
    };
    const shallow = list.items.find((item) => item.bitDepth === 8 && item.widthPx === 120);
    const deep = list.items.find((item) => item.bitDepth === 16);
    expect(shallow).toBeDefined();
    expect(deep).toBeDefined();
    if (shallow === undefined || deep === undefined) return;

    // As stored: the octets of the file, with the validators.
    const original = await request.get(`/api/v1/products/${shallow.id}/image`);
    expect(original.status()).toBe(200);
    expect(original.headers()['content-type']).toBe('image/png');
    expect(original.headers()['x-image-variant']).toBe('original');
    expect(createHash('sha256').update(await original.body()).digest('hex')).toBe(before);
    const tag = original.headers()['etag'] ?? '';
    expect(tag).toContain('original');
    const same = await request.get(`/api/v1/products/${shallow.id}/image`, { headers: { 'If-None-Match': tag } });
    expect(same.status()).toBe(304);

    // A rendition, labelled, 8 bits; the size set is fixed.
    let rendition = await request.get(`/api/v1/products/${deep.id}/image`);
    for (let attempt = 0; attempt < 50 && rendition.status() === 503; attempt += 1) {
      await new Promise((done) => setTimeout(done, 100));
      rendition = await request.get(`/api/v1/products/${deep.id}/image`);
    }
    expect(rendition.status()).toBe(200);
    expect(rendition.headers()['x-image-variant']).toBe('display-rendition');
    expect((await rendition.body())[24]).toBe(8);
    for (const query of ['maxSide=1000', 'maxSide=0', 'size=1024', 'maxSide=1024&maxSide=2048']) {
      const refused = await request.get(`/api/v1/products/${shallow.id}/image?${query}`);
      expect(refused.status(), query).toBe(400);
    }
    expect((await request.get(`/api/v1/products/${UNKNOWN}/image`)).status()).toBe(404);
    expect(sha256(file)).toBe(before);
  });

  test('has no accessibility violation, contrast included, in both themes', async ({ page, request, server }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);
    const list = (await (await request.get('/api/v1/products?limit=1')).json()) as { items: { id: string }[] };
    const id = list.items[0]?.id ?? UNKNOWN;
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme });
      await page.goto(`/image-viewer?product=${id}`);
      await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
      await expect(page.locator('.viewer-fact', { hasText: 'Shown as' }).locator('dd')).not.toHaveText('—');
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations, scheme).toEqual([]);
    }
  });
});
