// SPDX-License-Identifier: GPL-3.0-or-later

import type { APIRequestContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { checkBothThemes, RULES, SCANS, seedGallery } from './support/publicGallery';
import { grayscalePng } from './support/store';

/**
 * The public gallery with the watermark (tasks 396, 397 and 401): the owner puts the mark on in the editor, the station makes the marked
 * copies of what it already has, and each file the gallery gives differs from the original only where the editor put the mark.
 */
test.describe.configure({ mode: 'serial' });
test.use({
  fullInterface: true,
  serverTag: 'public-gallery-watermark',
  serverConfig: {
    schemaVersion: 1,
    images: {
      enhancedProducts: true,
      enhancementRules: { loop: RULES.loop },
      publicGallery: { enabled: true, title: 'Synthetic station', products: ['rule:loop', 'channel:13', 'animation:loop'], maxAgeDays: 7 },
    },
  },
});

/** Images and animations of the gallery: the raw channel, the pictures of the rule and one animation. */
const PUBLISHED = 2 * SCANS + 1;

const field = (page: Page, name: string) => page.getByRole('textbox', { name, exact: true });

async function openImages(page: Page) {
  await page.goto('/configuration');
  await page.getByRole('navigation', { name: 'Configuration sections' }).getByRole('button', { name: 'Images', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Watermark' })).toBeVisible();
}

async function save(page: Page) {
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('No unsaved changes')).toBeVisible();
}

async function published(request: APIRequestContext): Promise<string[]> {
  const list = async (query: string) => ((await (await request.get(`/api/v1/public/gallery/products?${query}`)).json()) as { items: { id: string }[] }).items.map(({ id }) => id);
  return [...(await list('product=rule:loop&product=channel:13')), ...(await list('product=animation:loop'))];
}

/** Where two pictures differ, as fractions of the sides (`null`: nowhere). The first frame of an animation is compared. */
async function difference(page: Page, one: string, other: string): Promise<{ left: number; top: number; right: number; bottom: number } | null> {
  return page.evaluate(
    async ([a, b]) => {
      const pixels = async (url: string) => {
        // The browser may keep a picture of the gallery for some minutes; the station is asked again.
        const answer = await fetch(url, { cache: 'no-store' });
        if (!answer.ok) throw new Error(`${url}: ${String(answer.status)}`);
        const picture = await createImageBitmap(await answer.blob());
        const context = new OffscreenCanvas(picture.width, picture.height).getContext('2d');
        if (context === null) throw new Error('no canvas');
        context.drawImage(picture, 0, 0);
        return context.getImageData(0, 0, picture.width, picture.height);
      };
      const [first, second] = await Promise.all([pixels(a), pixels(b)]);
      if (first.width !== second.width || first.height !== second.height) throw new Error('the sizes differ');
      const box = { left: 1, top: 1, right: 0, bottom: 0 };
      for (let i = 0; i < first.data.length; i += 4) {
        if (Math.abs((first.data[i] ?? 0) - (second.data[i] ?? 0)) <= 16) continue;
        const x = ((i / 4) % first.width) / first.width;
        const y = Math.floor(i / 4 / first.width) / first.height;
        box.left = Math.min(box.left, x);
        box.top = Math.min(box.top, y);
        box.right = Math.max(box.right, x);
        box.bottom = Math.max(box.bottom, y);
      }
      return box.right === 0 ? null : box;
    },
    [one, other] as const,
  );
}

const original = (id: string) => `/api/v1/products/${id}/download`;
const shown = (id: string) => `/api/v1/public/gallery/products/${id}/download`;

test('refuses a logo that is no picture or is too large, and keeps a good one', async ({ page }) => {
  await openImages(page);
  await page.getByRole('radio', { name: 'Text and logo' }).check({ force: true });
  const file = page.locator('.watermark-panel input[type="file"]');
  await file.setInputFiles({ name: 'note.txt', mimeType: 'text/plain', buffer: Buffer.from('not a picture') });
  await expect(page.getByText('Choose a PNG, a JPEG or a WebP picture.')).toBeVisible();
  await file.setInputFiles({ name: 'large.png', mimeType: 'image/png', buffer: Buffer.alloc(2 * 1024 * 1024 + 1) });
  await expect(page.getByText('The file is larger than 2 MiB.')).toBeVisible();
  await file.setInputFiles({ name: 'logo.png', mimeType: 'image/png', buffer: grayscalePng(64, 64, 3, 8) });
  await expect(page.getByAltText('The logo stored on this station')).toBeVisible();
});

test('every published file is marked where the editor put the mark, and no original is given', async ({ page, request, server }) => {
  test.setTimeout(240_000);
  await seedGallery(request, server, ['loop']);
  await page.goto('/public');
  const before = await published(request);
  expect(before).toHaveLength(PUBLISHED);

  for (const id of before) expect(await difference(page, original(id), shown(id)), 'without the mark').toBeNull();

  await openImages(page);
  await page.getByRole('radio', { name: /Public gallery only/ }).check({ force: true });
  await expect(page.getByText(/Saving this makes the public gallery show a product only after its marked copy exists/)).toBeVisible();
  await page.getByRole('textbox', { name: 'Text of the mark' }).fill('SYNTHETIC');
  await page.getByRole('button', { name: 'Top left' }).click();
  await field(page, 'Width (%)').fill('40');
  const read = async (name: string) => Number.parseFloat(await field(page, name).inputValue()) / 100;
  await save(page);
  const area = { left: await read('From the left (%)'), top: await read('From the top (%)'), width: await read('Width (%)'), height: await read('Height (%)') };
  // The copies of what is there are made one by one, and the panel says when all are ready.
  await expect(page.getByText(/^\d+ products have their marked copy/)).toBeVisible();
  await expect(page.getByText('Every published product has the marked copy of the saved mark.')).toBeVisible({ timeout: 120_000 });
  await expect(page.getByText(`${String(PUBLISHED)} products have their marked copy.`)).toBeVisible();

  await page.goto('/public');
  const after = await published(request);
  expect([...after].sort()).toEqual([...before].sort());
  for (const id of after) {
    const changed = await difference(page, original(id), shown(id));
    expect(changed, id).not.toBeNull();
    // The shadow and the rounding of the pixels may leave the rectangle by a little.
    expect(changed?.left).toBeGreaterThanOrEqual(area.left - 0.02);
    expect(changed?.top).toBeGreaterThanOrEqual(area.top - 0.02);
    expect(changed?.right).toBeLessThanOrEqual(area.left + area.width + 0.02);
    expect(changed?.bottom).toBeLessThanOrEqual(area.top + area.height + 0.02);
  }
  for (const guess of ['original', 'file', 'raw', 'image?original=true']) {
    const answer = await request.get(`/api/v1/public/gallery/products/${after[0] ?? ''}/${guess}`);
    if (answer.ok()) expect(await difference(page, original(after[0] ?? ''), `/api/v1/public/gallery/products/${after[0] ?? ''}/${guess}`), guess).not.toBeNull();
    else expect([400, 404], guess).toContain(answer.status());
  }
});

test('the mark goes off and on again', async ({ page, request }) => {
  test.setTimeout(180_000);
  await openImages(page);
  await page.getByRole('radio', { name: /^Nowhere/ }).check({ force: true });
  await save(page);
  await expect.poll(async () => (await published(request)).length).toBe(PUBLISHED);
  const [first = ''] = await published(request);
  expect(await difference(page, original(first), shown(first))).toBeNull();
  await page.getByRole('radio', { name: /Public gallery only/ }).check({ force: true });
  await save(page);
  await expect.poll(async () => (await published(request)).length, { timeout: 120_000 }).toBe(PUBLISHED);
  expect(await difference(page, original(first), shown(first))).not.toBeNull();
  await checkBothThemes(page, 'images page with the mark on');
});
