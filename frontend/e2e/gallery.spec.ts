// SPDX-License-Identifier: GPL-3.0-or-later

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';

/** A 16-bit grayscale PNG of `width` x `height` pixels with a diagonal gradient. */
function grayscalePng(width: number, height: number, seed: number): Buffer {
  const raw = Buffer.alloc(height * (1 + width * 2));
  for (let y = 0; y < height; y += 1) {
    const row = y * (1 + width * 2);
    raw[row] = 0;
    for (let x = 0; x < width; x += 1) {
      raw.writeUInt16BE(((x * 700 + y * 500 + seed * 3000) % 65_536), row + 1 + x * 2);
    }
  }
  const chunk = (type: string, data: Buffer): Buffer => {
    const body = Buffer.concat([Buffer.from(type, 'latin1'), data]);
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const checksum = Buffer.alloc(4);
    checksum.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, checksum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = 16;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

const IMAGES = 30;

/** Writes the products the store would have written (a PNG and its record) in the layout of the store. */
function writeFixtureStore(dataDir: string): void {
  const directory = join(dataDir, 'products', 'goes-19', '2026', '11', '14', 'image-abi');
  mkdirSync(directory, { recursive: true });
  for (let n = 0; n < IMAGES; n += 1) {
    const name = `fixture-${String(n).padStart(2, '0')}.png`;
    writeFileSync(join(directory, name), grayscalePng(96, 64, n));
    const minute = String(n).padStart(2, '0');
    writeFileSync(
      join(directory, `${name}.record`),
      [
        'format=swr-product-record/1',
        `product=${name}`,
        'type=image-abi',
        n % 7 === 0 ? 'status=incomplete' : 'status=complete',
        'image.satellite=GOES-19',
        'image.channel=C13',
        'image.region=Full Disk',
        `image.time_utc=2026-11-14T12:${minute}:00Z`,
        'image.format=png',
        '',
      ].join('\n'),
    );
  }
}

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

    // A card opens the viewer route with the product identifier (the viewer is task 090).
    await cards.first().getByRole('link').click();
    await expect(page).toHaveURL(/\/image-viewer\?product=[0-9a-f]{32}$/);
    await expect(page.getByText('Not Implemented')).toBeVisible();
  });

  test('has no accessibility violation with images in the grid', async ({ page }) => {
    await page.goto('/image-gallery');
    await expect(page.locator('.thumb-card')).toHaveCount(24);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });
});
