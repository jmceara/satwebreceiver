// SPDX-License-Identifier: GPL-3.0-or-later

import type { APIRequestContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';
import { colouredSamples } from './support/pictures';
import { writeScanProduct } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'false-colour' });

/**
 * False colour (task 105) through the real binary: the Goestools-style 2-D lookup of channels 02 and 13 is previewed as a
 * colour picture, labelled as a visual enhancement with its credit, stored as a version with its parents, and a table
 * imported through the API is found by a recipe. The scan is synthetic: a gradient per channel, channel 13 at half size.
 */
test.describe.configure({ mode: 'serial' });
test.use({ serverConfig: { schemaVersion: 1 } });

const FULL = { width: 250, height: 170 } as const;
const HALF = { width: 125, height: 85 } as const;

const SCAN = [
  { name: 'fc-02.png', channel: '2', time: '2026-11-10T12:00:00Z', ...FULL, seed: 1 },
  { name: 'fc-13.png', channel: '13', time: '2026-11-10T12:00:05Z', ...HALF, seed: 2 },
] as const;

interface Item {
  id: string;
  channel: string | null;
}

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

async function previewLoaded(page: Page): Promise<[number, number]> {
  const image = page.getByRole('img', { name: /^Preview of the RGB composition/ });
  await expect(image).toBeVisible({ timeout: 20_000 });
  await expect.poll(async () => image.evaluate((element: HTMLImageElement) => element.complete && element.naturalWidth > 0)).toBe(true);
  return image.evaluate((element: HTMLImageElement) => [element.naturalWidth, element.naturalHeight] as [number, number]);
}

test('a false colour recipe is previewed, labelled with its credit, stored with its parents and listed', async ({ page, request, server }) => {
  for (const product of SCAN) writeScanProduct(server.dataDir, product);
  await reindex(request, server.url);
  const all = ((await (await request.get('/api/v1/products?limit=50')).json()) as { items: Item[] }).items;
  const anchor = all.find((item) => item.channel === '2')?.id ?? '';
  expect(anchor).not.toBe('');

  await page.goto(`/image-enhancement?product=${anchor}`);
  await page.getByRole('tab', { name: 'RGB composition' }).click();
  await page.getByLabel('Recipe', { exact: true }).selectOption('example:false-colour-fc');

  // Labelled as an example and a visual enhancement, with the credit of the table.
  await expect(page.getByText('Visual enhancement').first()).toBeVisible();
  await expect(page.getByText(/Harry Dove-Robinson/).first()).toBeVisible();

  // The smaller channel 13 is brought to the grid of channel 02.
  expect(await previewLoaded(page)).toEqual([FULL.width, FULL.height]);
  expect(await colouredSamples(page.getByRole('img', { name: /^Preview of the RGB composition/ }))).toBeGreaterThan(500);

  await page.getByRole('button', { name: 'Save composition' }).click();
  await expect(page.getByText('Composition stored')).toBeVisible({ timeout: 30_000 });
  const versions = (await (await request.get(`/api/v1/products/${anchor}/enhancements`)).json()) as {
    items: { channels: number; widthPx: number; parents: { role: string; channel: string }[] }[];
  };
  expect(versions.items).toHaveLength(1);
  expect(versions.items[0]?.channels).toBe(3);
  expect(versions.items[0]?.widthPx).toBe(FULL.width);
  expect(versions.items[0]?.parents.map((p) => [p.role, p.channel])).toEqual([
    ['red', '2'],
    ['green', '13'],
    ['blue', '13'],
  ]);

  // The stored picture opens with the text that says what it is, below it and inside a phone (task 449).
  const stored = (versions.items[0] as unknown as Item).id;
  await page.setViewportSize({ width: 360, height: 740 });
  await page.goto(`/image-viewer?product=${stored}`);
  const meaning = page.getByRole('region', { name: 'The Earth in colour, by day' });
  await expect(meaning).toContainText('What the colours say');
  const picture = await page.locator('.viewer-stage').boundingBox();
  const text = await meaning.boundingBox();
  expect(text?.y ?? 0).toBeGreaterThanOrEqual((picture?.y ?? 0) + (picture?.height ?? 0));
  expect(await layoutProblems(page)).toEqual([]);
});

test('the built-in tables are listed with their credit and a bad import is refused', async ({ request, server }) => {
  const listed = (await (await request.get('/api/v1/image-tables-2d')).json()) as { builtin: { id: string; credit: { author: string } }[] };
  expect(listed.builtin.map((t) => t.id)).toEqual(['wxstar', 'wxstar-sat20', 'usradioguy', 'usradioguy-night', 'usradioguy-natural', 'usradioguy-day-night', 'himawari9', 'himawari9-night', 'split-window']);
  expect(listed.builtin[0]?.credit.author).toBe('Harry Dove-Robinson');
  const refused = await request.post('/api/v1/image-tables-2d', {
    headers: { Origin: server.url },
    data: { id: 'bad', title: 'Bad', tablePngBase64: Buffer.from('not a png').toString('base64') },
  });
  expect(refused.status()).toBe(400);
});
