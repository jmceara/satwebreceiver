// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

import type { APIRequestContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { colouredSamples, loaded } from './support/pictures';
import { syntheticDataFunction, writeScanProduct } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'colour-version' });

/**
 * Colour derived versions (task 251) through the real binary: a gradient or colour map result is stored, listed in the
 * gallery with a colour thumbnail, opened in the viewer with its preview and tiles, read as a colour under the cursor,
 * and survives a restart; the original and a grayscale version behave as before.
 */
test.describe.configure({ mode: 'serial' });
// A server of its own (a different configuration makes a new worker): the other specs count the images of a clean store,
// and these tests leave originals, versions and recipes behind.
test.use({ serverConfig: { schemaVersion: 1 } });

const sha256 = (bytes: Buffer): string => createHash('sha256').update(bytes).digest('hex');

/** An original larger than the preview (it has zoom tiles), with the data function a gradient needs. */
const SOURCE = { name: 'colour-source.png', channel: '13', time: '2026-11-10T09:00:00Z', width: 2800, height: 1900 } as const;

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

async function sourceId(request: APIRequestContext): Promise<string> {
  const list = (await (await request.get('/api/v1/products?limit=200')).json()) as { items: { id: string; widthPx: number | null }[] };
  const found = list.items.find((item) => item.widthPx === SOURCE.width);
  expect(found).toBeDefined();
  return found?.id ?? '';
}

interface Version {
  id: string;
  kind: string;
  channels: number;
  bitDepth: number;
  checksum: string;
  widthPx: number;
  heightPx: number;
}

async function versionsOf(request: APIRequestContext, id: string): Promise<Version[]> {
  return ((await (await request.get(`/api/v1/products/${id}/enhancements`)).json()) as { items: Version[] }).items;
}

async function addStep(page: Page, operation: string): Promise<void> {
  await page.getByLabel('Operation', { exact: true }).selectOption(operation);
  await page.getByRole('button', { name: 'Add step' }).click();
}

test.describe('Colour versions served by the real binary', () => {
  let original = '';
  let hash = '';
  let path = '';
  let colour: Version | undefined;

  test('a gradient result is saved, listed with a colour thumbnail and the original is untouched', async ({ page, request, server }) => {
    path = writeScanProduct(server.dataDir, { ...SOURCE, dataFunction: syntheticDataFunction() });
    await reindex(request, server.url);
    original = await sourceId(request);
    hash = sha256(readFileSync(path));

    await page.goto(`/image-enhancement?product=${original}`);
    await addStep(page, 'gradient');
    // The preview is a colour picture and the screen says it is saved as a colour version.
    const preview = page.getByRole('img', { name: /^Enhanced:/ });
    await loaded(preview);
    expect(await colouredSamples(preview)).toBeGreaterThan(100);
    await expect(page.getByText('Colour result')).toBeVisible();
    await expect(page.getByText(/Saved, it becomes a colour version/)).toBeVisible();

    const save = page.getByRole('button', { name: 'Save as a new version' });
    await expect(save).toBeEnabled();
    await save.click();
    await expect(page.getByText('Version stored')).toBeVisible({ timeout: 30_000 });

    const versions = await versionsOf(request, original);
    expect(versions).toHaveLength(1);
    colour = versions[0];
    expect(colour?.channels).toBe(3);
    expect(colour?.bitDepth).toBe(8);
    expect([colour?.widthPx, colour?.heightPx]).toEqual([SOURCE.width, SOURCE.height]);
    await expect(page.locator('ul.enhance-versions > li.enhance-version')).toHaveCount(1);
    await expect(page.locator('ul.enhance-versions > li.enhance-version').getByText('RGB colour')).toBeVisible();

    // The same chain is the same version.
    await save.click();
    await expect(page.getByText('Already stored')).toBeVisible();
    expect(await versionsOf(request, original)).toHaveLength(1);
    expect(sha256(readFileSync(path))).toBe(hash);
    expect(sha256(await (await request.get(`/api/v1/products/${original}/download`)).body())).toBe(hash);

    // A step cannot follow a colour result, and the screen says why.
    await page.getByLabel('Operation', { exact: true }).selectOption('invert');
    await expect(page.getByRole('button', { name: 'Add step' })).toBeDisabled();
  });

  test('the version is in the gallery with a colour thumbnail and opens in the viewer with its picture and tiles', async ({ page, request }) => {
    expect(colour).toBeDefined();
    if (colour === undefined) return;
    const listed = (await (await request.get('/api/v1/products?type=enhanced')).json()) as { items: { id: string; derivedFrom?: string }[] };
    expect(listed.items.map((item) => item.id)).toContain(colour.id);

    await page.goto('/image-gallery?type=enhanced');
    const card = page.locator('.thumb-card', { has: page.locator(`a[href*="${colour.id}"]`) });
    await expect(card).toHaveCount(1);
    await expect(card.getByText('Enhanced version')).toBeVisible();
    const thumbnail = card.locator('img').first();
    await loaded(thumbnail);
    expect(await colouredSamples(thumbnail), 'the thumbnail of a colour version is not gray').toBeGreaterThan(50);
    // The thumbnail resource itself, fetched, is a picture: the image on the screen holds a copy of it (`blob:`).
    const response = await request.get(`/api/v1/products/${colour.id}/thumbnail`);
    expect(response.status()).toBe(200);

    await card.getByRole('link').first().click();
    await expect(page).toHaveURL(new RegExp(`/image-viewer.*product=${colour.id}`));
    await expect(page.getByText(/Enhanced version of goes-19/)).toBeVisible();
    await expect(page.getByText(/This is a colour version: a picture to look at/)).toBeVisible();
    const picture = page.locator('.viewer-image');
    await loaded(picture);
    expect(await colouredSamples(picture)).toBeGreaterThan(100);
    // Enhance is disabled for a colour version, with its reason.
    await expect(page.getByRole('button', { name: 'Enhance' })).toBeDisabled();
    await expect(page.getByRole('link', { name: 'Enhance', exact: true })).toHaveCount(0);

    // Deep zoom: the tiles of a colour version are served and drawn in colour.
    const tile = page.waitForResponse((r) => /\/tiles\/\d+\/\d+\/\d+$/.test(r.url()) && r.status() === 200, { timeout: 60_000 });
    await page.getByRole('button', { name: 'Actual size (100 %)' }).click();
    await tile;
    await expect
      .poll(
        () =>
          page.locator('canvas.viewer-tiles').evaluate((canvas: HTMLCanvasElement) => {
            const context = canvas.getContext('2d');
            if (context === null) return 0;
            const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
            let coloured = 0;
            for (let i = 0; i < data.length; i += 4) {
              if ((data[i + 3] ?? 0) > 0 && (Math.abs((data[i] ?? 0) - (data[i + 1] ?? 0)) > 12 || Math.abs((data[i + 1] ?? 0) - (data[i + 2] ?? 0)) > 12)) coloured += 1;
            }
            return coloured;
          }),
        { timeout: 30_000 },
      )
      .toBeGreaterThan(50);

    // No picture of the viewer is broken.
    const broken = await page.evaluate(() => [...document.images].filter((image) => image.complete && image.naturalWidth === 0).map((image) => image.src));
    expect(broken).toEqual([]);

    // The pixel is a colour; the count is the one of its source image at the same place, named beside it.
    const stage = page.locator('.viewer-stage');
    await expect(page.locator('.setup-banner')).toBeVisible();
    await stage.scrollIntoViewIfNeeded();
    const box = await stage.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) return;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 3, box.y + box.height / 2 + 2);
    const readout = page.locator('.pixel-readout');
    await expect(readout).toBeVisible({ timeout: 10_000 });
    await expect(readout.getByText('Red, green, blue')).toBeVisible();
    await expect(readout.locator('dd', { hasText: /^\d+, \d+, \d+$/ })).toBeVisible();
    await expect(readout.getByText('Source pixel', { exact: true })).toBeVisible();
    await expect(readout.getByText('Count', { exact: true })).toBeVisible();
    await expect(page.getByText(/A colour is not a measurement/)).toBeVisible();
    await expect(page.getByText(/^Not received/)).toHaveCount(0);
  });

  test('the version survives a restart and a re-indexing, and its files are still served', async ({ page, request, server }) => {
    expect(colour).toBeDefined();
    if (colour === undefined) return;
    await server.restart();
    const listed = (await (await request.get('/api/v1/products?type=enhanced')).json()) as { items: { id: string }[] };
    expect(listed.items.map((item) => item.id)).toContain(colour.id);
    await reindex(request, server.url);
    const after = (await (await request.get('/api/v1/products?type=enhanced')).json()) as { items: { id: string }[] };
    expect(after.items.map((item) => item.id), 'listed again after the re-indexing').toContain(colour.id);
    expect(await versionsOf(request, original)).toHaveLength(1);

    await page.goto(`/image-viewer?product=${colour.id}`);
    await loaded(page.locator('.viewer-image'));
    const download = await request.get(`/api/v1/products/${original}/exports/${colour.id}/download`);
    expect(download.status()).toBe(200);
    expect(sha256(await download.body())).toBe(colour.checksum);
    expect(sha256(readFileSync(path))).toBe(hash);
  });

  test('a grayscale version and the original behave as before', async ({ page, request }) => {
    // A grayscale version of the same original, next to the colour one.
    await page.goto(`/image-enhancement?product=${original}`);
    await addStep(page, 'levels');
    await page.getByLabel('Black point (%)').fill('10');
    await loaded(page.getByRole('img', { name: /^Enhanced:/ }));
    await expect(page.getByText('Colour result')).toHaveCount(0);
    await page.getByRole('button', { name: 'Save as a new version' }).click();
    await expect(page.getByText('Version stored')).toBeVisible({ timeout: 30_000 });
    const versions = await versionsOf(request, original);
    expect(versions).toHaveLength(2);
    const gray = versions.find((version) => version.id !== colour?.id);
    expect(gray?.channels ?? 1).toBe(1);
    expect(gray?.bitDepth).toBe(8);

    // The grayscale version is read as a count, and Enhance stays available for it.
    await page.goto(`/image-viewer?product=${gray?.id ?? ''}`);
    await loaded(page.locator('.viewer-image'));
    await expect(page.getByRole('link', { name: 'Enhance', exact: true })).toBeVisible();
    // The original: its pixel has a count and a value, no colour.
    await page.goto(`/image-viewer?product=${original}`);
    await loaded(page.locator('.viewer-image'));
    await expect(page.locator('.setup-banner')).toBeVisible();
    await page.locator('.viewer-stage').scrollIntoViewIfNeeded();
    const box = await page.locator('.viewer-stage').boundingBox();
    expect(box).not.toBeNull();
    if (box === null) return;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 3, box.y + box.height / 2 + 2);
    const readout = page.locator('.pixel-readout');
    await expect(readout.getByText('Count', { exact: true })).toBeVisible({ timeout: 10_000 });
    await expect(readout.getByText('Red, green, blue')).toHaveCount(0);
    await expect(page.getByRole('link', { name: 'Enhance', exact: true })).toBeVisible();
    expect(sha256(readFileSync(path))).toBe(hash);
  });

  test('a colour map saves too, and a gradient with transparency is stored as RGBA and read with its opacity', async ({ page, request }) => {
    await page.goto(`/image-enhancement?product=${original}`);
    await addStep(page, 'colormap');
    await loaded(page.getByRole('img', { name: /^Enhanced:/ }));
    await page.getByRole('button', { name: 'Save as a new version' }).click();
    await expect(page.getByText('Version stored')).toBeVisible({ timeout: 30_000 });
    expect((await versionsOf(request, original)).filter((version) => version.channels === 3)).toHaveLength(2);

    // A gradient whose preset has transparent stops makes four channels.
    await page.getByRole('button', { name: 'Reset to original' }).click();
    await addStep(page, 'gradient');
    await page.getByLabel('Table', { exact: true }).selectOption({ label: 'SatDump, longwave infrared, transparent' });
    await loaded(page.getByRole('img', { name: /^Enhanced:/ }));
    await page.getByRole('button', { name: 'Save as a new version' }).click();
    await expect(page.getByText('Version stored')).toBeVisible({ timeout: 30_000 });
    const rgba = (await versionsOf(request, original)).find((version) => version.channels === 4);
    expect(rgba).toBeDefined();
    await expect(page.getByText('RGBA colour (with transparency)').first()).toBeVisible();

    await page.goto(`/image-viewer?product=${rgba?.id ?? ''}`);
    await loaded(page.locator('.viewer-image'));
    await expect(page.locator('.setup-banner')).toBeVisible();
    await page.locator('.viewer-stage').scrollIntoViewIfNeeded();
    const box = await page.locator('.viewer-stage').boundingBox();
    expect(box).not.toBeNull();
    if (box === null) return;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 3, box.y + box.height / 2 + 2);
    const readout = page.locator('.pixel-readout');
    await expect(readout.getByText('Opacity')).toBeVisible({ timeout: 10_000 });
    await expect(readout.getByText('Source pixel', { exact: true })).toBeVisible();
  });
  test('a colour version of an incomplete original is stored and says the original was incomplete', async ({ page, request, server }) => {
    writeScanProduct(server.dataDir, {
      name: 'colour-incomplete.png',
      channel: '13',
      time: '2026-11-10T08:00:00Z',
      width: 310,
      height: 210,
      status: 'incomplete',
      dataFunction: syntheticDataFunction(),
    });
    await reindex(request, server.url);
    const list = (await (await request.get('/api/v1/products?limit=200')).json()) as { items: { id: string; widthPx: number | null }[] };
    const incomplete = list.items.find((item) => item.widthPx === 310)?.id ?? '';
    expect(incomplete).not.toBe('');
    await page.goto(`/image-enhancement?product=${incomplete}`);
    await addStep(page, 'gradient');
    await loaded(page.getByRole('img', { name: /^Enhanced:/ }));
    await page.getByRole('button', { name: 'Save as a new version' }).click();
    await expect(page.getByText('Version stored')).toBeVisible({ timeout: 30_000 });
    const [stored] = await versionsOf(request, incomplete);
    expect(stored?.channels).toBe(3);
    await page.goto(`/image-viewer?product=${stored?.id ?? ''}`);
    expect(await colouredSamples(page.locator('.viewer-image'))).toBeGreaterThan(50);
    await expect(page.getByText(/The original was received incomplete, so this version is too/)).toBeVisible();
  });
});
