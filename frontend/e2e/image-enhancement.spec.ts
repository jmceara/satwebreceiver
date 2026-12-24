// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { writeEightBitProduct } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'image-enhancement' });

test.describe.configure({ mode: 'serial' });

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

const sha256 = (bytes: Buffer): string => createHash('sha256').update(bytes).digest('hex');

/** The width and height a PNG declares in its header. */
const pngSize = (bytes: Buffer): [number, number] => [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];

async function productId(request: APIRequestContext): Promise<string> {
  const list = (await (await request.get('/api/v1/products?limit=200')).json()) as {
    items: { id: string; bitDepth: number | null; widthPx: number | null }[];
  };
  const found = list.items.find((item) => item.bitDepth === 8 && item.widthPx === 120);
  expect(found).toBeDefined();
  return found?.id ?? '';
}

async function pictureLoaded(page: Page, name: RegExp): Promise<[number, number]> {
  const image = page.getByRole('img', { name });
  await expect(image).toBeVisible({ timeout: 20_000 });
  await expect
    .poll(async () => image.evaluate((element: HTMLImageElement) => element.complete && element.naturalWidth > 0))
    .toBe(true);
  return image.evaluate((element: HTMLImageElement) => [element.naturalWidth, element.naturalHeight] as [number, number]);
}

test.describe('Image Enhancement served by the real binary', () => {
  test('opens the gallery when no image was chosen (task 271) and says an unknown one was not found', async ({ page }) => {
    await page.goto('/image-enhancement');
    await expect(page).toHaveURL(/\/image-gallery$/);
    await page.goto(`/image-enhancement?product=${'0'.repeat(32)}&page=1&size=48`);
    await expect(page.getByText('Image not found')).toBeVisible();
    await page.getByRole('link', { name: 'Back to the gallery' }).first().click();
    await expect(page).toHaveURL(/\/image-gallery\?page=1&size=48$/);
  });

  test('enhances an image, stores the version and returns to the untouched original', async ({ page, request, server }) => {
    const path = writeEightBitProduct(server.dataDir);
    await reindex(request, server.url);
    const id = await productId(request);
    const before = sha256(readFileSync(path));

    // From the viewer: the Enhance action opens the screen with the product and the way back.
    await page.goto(`/image-viewer?product=${id}&page=1&size=48`);
    await page.getByRole('link', { name: 'Enhance' }).click();
    await expect(page).toHaveURL(new RegExp(`/image-enhancement\\?page=1&size=48&product=${id}$`));
    await expect(page.getByText('No step yet')).toBeVisible();
    // With no step the enhanced picture is the original, at its own size.
    expect(await pictureLoaded(page, /Original \(no step in the chain\)/)).toEqual([120, 80]);

    // Levels, with the black point at 20 %: the form comes from the server's descriptors.
    await page.getByLabel('Operation', { exact: true }).selectOption('levels');
    await page.getByRole('button', { name: 'Add step' }).click();
    await page.getByLabel('Black point (%)').fill('20');
    expect(await pictureLoaded(page, /^Enhanced:/)).toEqual([120, 80]);
    await expect(page.getByText(/Preview 120 × 80 px of an image of 120 × 80 px/)).toBeVisible();
    await expect(page.getByText(/Image bit depth: 8 bit/)).toBeVisible();

    // A quarter turn swaps the sides of the picture.
    await page.getByLabel('Operation', { exact: true }).selectOption('rotate');
    await page.getByRole('button', { name: 'Add step' }).click();
    await expect(page.getByText(/Preview 80 × 120 px/)).toBeVisible();

    // Before and after, side by side.
    await page.getByRole('radio', { name: 'Side by side' }).check({ force: true });
    await expect(page.getByRole('img', { name: /^Enhanced:/ })).toBeVisible();
    await expect(page.getByRole('img', { name: /^Original:/ })).toBeVisible();

    // A value outside its range is marked and blocks saving; the server is not asked for it.
    await page.getByLabel('Black point (%)').fill('150');
    await expect(page.getByText('Use a value from 0.00 to 100.00.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Save as a new version' })).toBeDisabled();
    await page.getByLabel('Black point (%)').fill('20');
    await expect(page.getByRole('button', { name: 'Save as a new version' })).toBeEnabled();

    // Save: a derived version, with its chain recorded.
    await page.getByRole('button', { name: 'Save as a new version' }).click();
    await expect(page.getByText('Version stored')).toBeVisible({ timeout: 20_000 });
    const versions = (await (await request.get(`/api/v1/products/${id}/enhancements`)).json()) as {
      items: { id: string; kind: string; widthPx: number; heightPx: number; chain: { id: string; parameters: Record<string, unknown> }[]; checksum: string }[];
    };
    expect(versions.items).toHaveLength(1);
    const [stored] = versions.items;
    if (stored === undefined) return;
    expect(stored.kind).toBe('enhanced');
    expect([stored.widthPx, stored.heightPx]).toEqual([80, 120]);
    expect(stored.chain.map((step) => step.id)).toEqual(['levels', 'rotate']);
    expect(stored.chain[0]?.parameters).toEqual({ blackPoint: 2000, whitePoint: 10_000 });
    await expect(page.locator('.enhance-version')).toHaveCount(1);
    // The version is an indexed product of its own: the module links to it and says where it is listed.
    await expect(page.getByText(/listed in the Image Gallery under product type Enhanced/).first()).toBeVisible();
    await expect(page.getByRole('link', { name: 'Open in viewer' }).first()).toHaveAttribute('href', new RegExp(`product=${stored.id}$`));

    // The same chain again is the same version.
    await page.getByRole('button', { name: 'Save as a new version' }).click();
    await expect(page.getByText('Already stored')).toBeVisible();
    await expect(page.locator('.enhance-version')).toHaveCount(1);

    // The version downloads as a PNG of its own; the original is byte for byte what was received.
    const download = await request.get(`/api/v1/products/${id}/exports/${stored.id}/download`);
    expect(download.status()).toBe(200);
    const file = await download.body();
    expect(pngSize(file)).toEqual([80, 120]);
    expect(sha256(file)).toBe(stored.checksum);
    expect(sha256(file)).not.toBe(before);
    expect(sha256(readFileSync(path))).toBe(before);
    expect(sha256(await (await request.get(`/api/v1/products/${id}/download`)).body())).toBe(before);

    // Revert: the chain empties and the original is what the screen shows.
    await page.getByRole('button', { name: 'Reset to original' }).click();
    await expect(page.getByText('No step yet')).toBeVisible();
    await expect(page.getByText('The chain has no step: this is the original.')).toBeVisible();
    await page.getByRole('radio', { name: 'Enhanced' }).check({ force: true });
    expect(await pictureLoaded(page, /^Original \(no step in the chain\)/)).toEqual([120, 80]);
    expect(sha256(readFileSync(path))).toBe(before);

    // The saved version brings its chain back into the editor.
    await page.getByRole('button', { name: 'Load chain into editor' }).click();
    await expect(page.getByLabel('Black point (%)')).toHaveValue('20.00');
    await expect(page.getByRole('heading', { level: 3, name: '2. Rotate' })).toBeVisible();
    await page.getByRole('button', { name: 'Show picture' }).click();
    expect(await pictureLoaded(page, /Picture of the saved version/)).toEqual([80, 120]);
    expect(sha256(readFileSync(path))).toBe(before);

    // The version is in the gallery, filtered by its type, as an enhanced version, and the received image is not.
    const listed = (await (await request.get('/api/v1/products?type=enhanced')).json()) as {
      items: { id: string; productType: string; derivedFrom?: string }[];
    };
    expect(listed.items.map((item) => [item.id, item.productType, item.derivedFrom])).toEqual([[stored.id, 'enhanced', id]]);
    await page.getByRole('link', { name: 'Show them in the gallery' }).click();
    await expect(page).toHaveURL(/\/image-gallery\?type=enhanced$/);
    const cards = page.locator('.thumb-card');
    await expect(cards).toHaveCount(1);
    await expect(cards.first().getByText('Enhanced version')).toBeVisible();
    await expect(cards.first().locator('.thumb-type')).toHaveText('Enhanced');
    await expect(page.getByRole('checkbox', { name: /^Enhanced/ })).toBeChecked();

    // It opens in the viewer with the notice, the link to the received original and the Enhance action.
    await cards.first().getByRole('link').first().click();
    await expect(page).toHaveURL(new RegExp(`/image-viewer.*product=${stored.id}`));
    await expect(page.getByText(/Enhanced version of goes-19/)).toBeVisible();
    expect(await pictureLoaded(page, /goes-19/)).toEqual([80, 120]);
    await expect(page.getByRole('link', { name: 'Enhance', exact: true })).toBeVisible();
    await page.getByRole('link', { name: 'Open the original in the viewer' }).click();
    await expect(page).toHaveURL(new RegExp(`product=${id}`));
    await expect(page.getByText(/Enhanced version of/)).toHaveCount(0);
    expect(sha256(readFileSync(path))).toBe(before);
  });

  test('has no accessibility violation, contrast included, in both themes', async ({ page, request, server }) => {
    writeEightBitProduct(server.dataDir);
    await reindex(request, server.url);
    const id = await productId(request);
    for (const theme of ['light', 'dark']) {
      await page.addInitScript((value) => {
        // The browser copy keeps the theme read at the first load.
        window.localStorage.removeItem('swr.uiPreferences');
        window.localStorage.setItem('swr.theme', value);
      }, theme);
      await page.goto(`/image-enhancement?product=${id}`);
      await page.getByLabel('Operation', { exact: true }).selectOption('levels');
      await page.getByRole('button', { name: 'Add step' }).click();
      await pictureLoaded(page, /^Enhanced:/);
      await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations.map((violation) => violation.id), theme).toEqual([]);
    }
  });

  test.describe('on a phone', () => {
    test.use({ viewport: { width: 360, height: 740 }, hasTouch: true, isMobile: true });

    test('fits 360 px with a chain and a preview, and its controls are touch-sized', async ({ page, request, server }) => {
      writeEightBitProduct(server.dataDir);
      await reindex(request, server.url);
      const id = await productId(request);
      await page.goto(`/image-enhancement?product=${id}`);
      await page.getByLabel('Operation', { exact: true }).selectOption('levels');
      await page.getByRole('button', { name: 'Add step' }).click();
      await pictureLoaded(page, /^Enhanced:/);
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(overflow).toBeLessThanOrEqual(0);
      const small = await page.evaluate(() => {
        const found: string[] = [];
        for (const element of document.querySelectorAll<HTMLElement>('main button, main a[href], main select, main input:not([type="hidden"])')) {
          const box = element.getBoundingClientRect();
          if (box.width <= 1 || box.height <= 1) continue;
          // A link inside a sentence is inline text (WCAG 2.5.8), as in the route audit of mobile-layout.spec.ts.
          if (element.matches('p a')) continue;
          const label = element instanceof HTMLInputElement && /^(checkbox|radio)$/.test(element.type) ? element.closest('label') : null;
          const target = label === null ? box : label.getBoundingClientRect();
          if (target.width < 44 || target.height < 44) found.push(`${element.tagName.toLowerCase()}.${element.className} ${String(Math.round(target.width))}x${String(Math.round(target.height))}`);
        }
        return found;
      });
      expect(small).toEqual([]);
    });
  });
});
