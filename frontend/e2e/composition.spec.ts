// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

import type { APIRequestContext, Locator, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { colouredSamples, loaded } from './support/pictures';
import { writeScanProduct } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'composition' });

/**
 * RGB composition (task 104) through the real binary: the roles of a recipe are resolved against the scan of an image,
 * the preview is a colour picture, a composition is stored with its three parents, listed under each of them and in the
 * viewer, and the recipes of the library are saved, replaced and deleted. The scan is synthetic: a gradient per channel.
 */
test.describe.configure({ mode: 'serial' });
// A server of its own (a different configuration makes a new worker): the other specs count the images of a clean store,
// and these tests leave originals, versions and recipes behind.
test.use({ serverConfig: { schemaVersion: 1 } });

const sha256 = (bytes: Buffer): string => createHash('sha256').update(bytes).digest('hex');

const FULL = { width: 250, height: 170 } as const;
const HALF = { width: 125, height: 85 } as const;

/** The scan: channels 13 and 2 at full size, channel 7 at half size, channel 15 received incomplete. */
const SCAN: readonly { name: string; channel: string; time: string; width: number; height: number; status?: 'incomplete'; satellite?: string; seed: number }[] = [
  { name: 'scan-13.png', channel: '13', time: '2026-11-10T12:00:00Z', ...FULL, seed: 1 },
  { name: 'scan-02.png', channel: '2', time: '2026-11-10T12:00:05Z', ...FULL, seed: 2 },
  { name: 'scan-07.png', channel: '7', time: '2026-11-10T12:00:10Z', ...HALF, seed: 3 },
  { name: 'scan-15.png', channel: '15', time: '2026-11-10T12:00:15Z', ...FULL, status: 'incomplete', seed: 4 },
  // Not of this scan: the next scan of the same satellite, and the same time of another satellite.
  { name: 'later-08.png', channel: '8', time: '2026-11-10T12:15:00Z', ...FULL, seed: 5 },
  { name: 'other-09.png', channel: '9', time: '2026-11-10T12:00:00Z', ...FULL, satellite: 'goes-18', seed: 6 },
];

interface Item {
  id: string;
  satellite: string;
  channel: string | null;
  time: string;
  widthPx: number | null;
}

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

async function items(request: APIRequestContext): Promise<Item[]> {
  return ((await (await request.get('/api/v1/products?limit=200')).json()) as { items: Item[] }).items;
}

/** The identifier of the image of `channel` at `time` (the scan files are told apart by those two). */
function idOf(all: readonly Item[], channel: string, time: string): string {
  const found = all.find((item) => item.channel === channel && item.time.startsWith(time.slice(0, 19)));
  expect(found, `channel ${channel} at ${time}`).toBeDefined();
  return found?.id ?? '';
}

const ids: Record<string, string> = {};
const paths: Record<string, string> = {};
const hashes: Record<string, string> = {};

function roleOf(page: Page, role: 'red' | 'green' | 'blue' | 'finish'): Locator {
  return page.locator(`section[data-role="${role}"]`);
}

async function openComposition(page: Page, anchor: string): Promise<void> {
  await page.goto(`/image-enhancement?product=${anchor}`);
  await page.getByRole('tab', { name: 'RGB composition' }).click();
  await expect(page.getByRole('tab', { name: 'RGB composition', selected: true })).toBeVisible();
}

/** Chooses the file of `channel` in the select of a role: its option reads `Channel 13 · time · size`. */
async function chooseChannel(page: Page, role: 'Red' | 'Green' | 'Blue', channel: string): Promise<void> {
  const select = page.getByLabel(`Channel for ${role}`, { exact: true });
  const value = await select.evaluate((element: HTMLSelectElement, wanted: string) => {
    const option = [...element.options].find((candidate) => candidate.text.startsWith(`Channel ${wanted} ·`));
    return option?.value ?? null;
  }, channel);
  expect(value, `${role}: an option for channel ${channel}`).not.toBeNull();
  await select.selectOption(value ?? '');
}

async function recipe(page: Page, value: string): Promise<void> {
  await page.getByLabel('Recipe', { exact: true }).selectOption(value);
}

async function previewLoaded(page: Page): Promise<[number, number]> {
  const image = page.getByRole('img', { name: /^Preview of the RGB composition/ });
  await expect(image).toBeVisible({ timeout: 20_000 });
  await expect.poll(async () => image.evaluate((element: HTMLImageElement) => element.complete && element.naturalWidth > 0)).toBe(true);
  return image.evaluate((element: HTMLImageElement) => [element.naturalWidth, element.naturalHeight] as [number, number]);
}

test.describe('RGB composition served by the real binary', () => {
  let versionId = '';

  test('resolves the roles of the examples against the scan: found, missing and refused, with reasons', async ({ page, request, server }) => {
    for (const product of SCAN) {
      paths[product.name] = writeScanProduct(server.dataDir, product);
      hashes[product.name] = sha256(readFileSync(paths[product.name] ?? ''));
    }
    await reindex(request, server.url);
    const all = await items(request);
    for (const product of SCAN) ids[product.name] = idOf(all, product.channel, product.time);

    await openComposition(page, ids['scan-13.png'] ?? '');
    await expect(page.getByLabel('Recipe', { exact: true })).toBeVisible();

    // Channels 7, 13 and 15: 15 was received incomplete, so it is refused on the blue role, with its reason.
    await recipe(page, 'example:ir-plain-7-13-15');
    await expect(page.getByText('Example, not a calibrated product').first()).toBeVisible();
    await expect(roleOf(page, 'red').locator('.composition-status')).toHaveAttribute('data-status', 'found');
    await expect(roleOf(page, 'green').locator('.composition-status')).toHaveAttribute('data-status', 'found');
    const blue = roleOf(page, 'blue').locator('.composition-status');
    await expect(blue).toHaveAttribute('data-status', 'refused');
    await expect(blue).toContainText('received incomplete');
    await expect(page.getByRole('button', { name: 'Save composition' })).toBeDisabled();
    await expect(page.getByRole('img', { name: /^Preview of the RGB composition/ })).toHaveCount(0);
    await expect(page.getByText(/The preview starts when the scan gives every role a file/)).toBeVisible();

    // Channels 7, 8 and 9: 8 exists only in the next scan and 9 only on another satellite, so both are missing.
    await recipe(page, 'example:ir-plain-7-8-9');
    await expect(roleOf(page, 'red').locator('.composition-status')).toHaveAttribute('data-status', 'found');
    await expect(roleOf(page, 'green').locator('.composition-status')).toHaveAttribute('data-status', 'missing');
    await expect(roleOf(page, 'blue').locator('.composition-status')).toHaveAttribute('data-status', 'missing');
    await expect(roleOf(page, 'green').locator('.composition-status')).toContainText('No complete original of channel 8');
    await expect(page.getByRole('button', { name: 'Save composition' })).toBeDisabled();

    // Channels 2 and 13: every role has a file, so the preview is a colour picture of the largest source.
    await recipe(page, 'example:visible-infrared-2-13');
    for (const role of ['red', 'green', 'blue'] as const) {
      await expect(roleOf(page, role).locator('.composition-status')).toHaveAttribute('data-status', 'found');
    }
    expect(await previewLoaded(page)).toEqual([FULL.width, FULL.height]);
    await expect(page.getByRole('button', { name: 'Save composition' })).toBeEnabled();
    // The version it would make does not exist yet, and nothing was stored by looking.
    expect(((await (await request.get(`/api/v1/products/${ids['scan-13.png'] ?? ''}/enhancements`)).json()) as { items: unknown[] }).items).toHaveLength(0);
  });

  test('stores a composition of three channels with all its parents, lists it under each source and opens it in the viewer', async ({ page, request }) => {
    const anchor = ids['scan-13.png'] ?? '';
    await openComposition(page, anchor);
    // A recipe of one's own: 13 as red, 2 as green and the half-size channel 7 as blue.
    await recipe(page, 'custom');
    await chooseChannel(page, 'Red', '13');
    await chooseChannel(page, 'Green', '2');
    await chooseChannel(page, 'Blue', '7');
    for (const role of ['red', 'green', 'blue'] as const) {
      await expect(roleOf(page, role).locator('.composition-status')).toHaveAttribute('data-status', 'found');
    }
    // The red role has an invert step: the steps of a role are applied to that channel alone.
    await page.getByRole('button', { name: 'Adjust Red' }).click();
    await page.getByLabel('Operation for Red').selectOption('invert');
    await page.getByRole('button', { name: 'Add step to Red' }).click();
    // The half-size channel is brought to the grid of the largest.
    expect(await previewLoaded(page)).toEqual([FULL.width, FULL.height]);
    expect(await colouredSamples(page.getByRole('img', { name: /^Preview of the RGB composition/ })), 'three different channels make colour').toBeGreaterThan(1000);

    await page.getByRole('button', { name: 'Save composition' }).click();
    await expect(page.getByText('Composition stored')).toBeVisible({ timeout: 30_000 });

    const versions = (await (await request.get(`/api/v1/products/${anchor}/enhancements`)).json()) as {
      items: { id: string; derivation: string; channels: number; bitDepth: number; widthPx: number; heightPx: number; chain: unknown; parents: { role: string; id: string; channel: string; available: boolean }[] }[];
    };
    expect(versions.items).toHaveLength(1);
    const [version] = versions.items;
    expect(version?.derivation).toBe('composition');
    expect(version?.channels).toBe(3);
    expect(version?.bitDepth).toBe(8);
    expect([version?.widthPx, version?.heightPx]).toEqual([FULL.width, FULL.height]);
    expect(version?.chain).toBeNull();
    expect(version?.parents.map((parent) => [parent.role, parent.id, parent.channel, parent.available])).toEqual([
      ['red', ids['scan-13.png'], '13', true],
      ['green', ids['scan-02.png'], '2', true],
      ['blue', ids['scan-07.png'], '7', true],
    ]);
    versionId = version?.id ?? '';

    // The saved versions of this screen show the sources by role and channel and offer the recipe, not a chain.
    const card = page.locator(`ul.enhance-versions > li.enhance-version[data-version="${versionId}"]`);
    await expect(card).toBeVisible();
    await expect(card.locator('ul[aria-label="Sources"] li[data-role]')).toHaveCount(3);
    await expect(card.getByText('RGB colour')).toBeVisible();
    await expect(card.getByRole('button', { name: 'Load recipe into editor' })).toBeVisible();
    await expect(card.getByRole('button', { name: 'Load chain into editor' })).toHaveCount(0);

    // The same recipe on the same files is the same version.
    await page.getByRole('button', { name: 'Save composition' }).click();
    await expect(page.getByText('Already stored')).toBeVisible();
    expect(((await (await request.get(`/api/v1/products/${anchor}/enhancements`)).json()) as { items: unknown[] }).items).toHaveLength(1);

    // The originals are byte for byte what was received.
    for (const product of SCAN) expect(sha256(readFileSync(paths[product.name] ?? '')), product.name).toBe(hashes[product.name]);

    // It is listed under each of its three sources, with its picture.
    for (const name of ['scan-02.png', 'scan-07.png']) {
      await page.goto(`/image-enhancement?product=${ids[name] ?? ''}`);
      await expect(page.locator(`ul.enhance-versions > li.enhance-version[data-version="${versionId}"]`)).toBeVisible();
      const picture = await request.get(`/api/v1/products/${ids[name] ?? ''}/enhancements/${versionId}/image`);
      expect(picture.status()).toBe(200);
    }
    // A source that has no part in it lists nothing.
    expect(((await (await request.get(`/api/v1/products/${ids['scan-15.png'] ?? ''}/enhancements`)).json()) as { items: unknown[] }).items).toHaveLength(0);

    // The gallery lists it once, beside its red source, as an enhanced version.
    const listed = (await (await request.get('/api/v1/products?type=enhanced')).json()) as { items: { id: string; channel?: string | null }[] };
    expect(listed.items.filter((item) => item.id === versionId)).toHaveLength(1);
    await page.goto('/image-gallery?type=enhanced');
    const galleryCard = page.locator('.thumb-card', { has: page.locator(`a[href*="${versionId}"]`) });
    await expect(galleryCard).toHaveCount(1);
    await expect(galleryCard.getByText('Enhanced version')).toBeVisible();
    const thumbnail = galleryCard.locator('img').first();
    await loaded(thumbnail);
    expect(await colouredSamples(thumbnail)).toBeGreaterThan(50);
  });

  test('opens in the viewer with a notice that links its three sources, and cannot be a source itself', async ({ page, request }) => {
    expect(versionId).not.toBe('');
    await page.goto(`/image-viewer?product=${versionId}`);
    await expect(page.getByText('RGB composition', { exact: true })).toBeVisible();
    await expect(page.getByRole('list', { name: 'Sources of the composition' }).getByRole('listitem')).toHaveCount(3);
    for (const role of ['Red', 'Green', 'Blue']) {
      await expect(page.getByRole('link', { name: `Open the ${role} source in the viewer` })).toBeVisible();
    }
    const picture = page.locator('.viewer-image');
    await expect(picture).toBeVisible({ timeout: 20_000 });
    await expect.poll(async () => picture.evaluate((element: HTMLImageElement) => element.complete && element.naturalWidth > 0)).toBe(true);
    expect(await colouredSamples(picture)).toBeGreaterThan(1000);
    await expect(page.getByRole('button', { name: 'Enhance' })).toBeDisabled();
    const broken = await page.evaluate(() => [...document.images].filter((image) => image.complete && image.naturalWidth === 0).map((image) => image.src));
    expect(broken).toEqual([]);

    // A source link goes to that original.
    await page.getByRole('link', { name: 'Open the Blue source in the viewer' }).click();
    await expect(page).toHaveURL(new RegExp(`product=${ids['scan-07.png'] ?? ''}`));
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });

    // The composition screen opened on a derived version says it cannot be a source and offers no sources.
    await openComposition(page, versionId);
    await expect(page.getByText('A derived version cannot be a source')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Save composition' })).toHaveCount(0);

    // The version survives a re-indexing.
    await reindex(request, page.url().split('/').slice(0, 3).join('/'));
    expect(((await (await request.get('/api/v1/products?type=enhanced')).json()) as { items: { id: string }[] }).items.map((item) => item.id)).toContain(versionId);
  });

  test('saves, replaces and deletes a recipe of the library', async ({ page, request }) => {
    await openComposition(page, ids['scan-13.png'] ?? '');
    await recipe(page, 'example:visible-infrared-2-13');
    await page.getByLabel('Name', { exact: true }).fill('My convection');
    await page.getByLabel('Description', { exact: true }).fill('A recipe of my own');
    await expect(page.getByText('Saved under the identifier my-convection.')).toBeVisible();
    await page.getByRole('button', { name: 'Save recipe' }).click();
    await expect(page.getByText('The recipe my-convection was saved.')).toBeVisible();
    const library = (await (await request.get('/api/v1/composition-recipes')).json()) as { items: { id: string; name: string }[] };
    expect(library.items.map((item) => [item.id, item.name])).toEqual([['my-convection', 'My convection']]);
    await expect(page.getByLabel('Recipe', { exact: true }).locator('option', { hasText: 'My convection' })).toHaveCount(1);

    // The saved recipe resolves like the example it came from.
    await recipe(page, 'saved:my-convection');
    for (const role of ['red', 'green', 'blue'] as const) {
      await expect(roleOf(page, role).locator('.composition-status')).toHaveAttribute('data-status', 'found');
    }
    expect(await previewLoaded(page)).toEqual([FULL.width, FULL.height]);

    // The same identifier asks before it replaces.
    await page.getByLabel('Description', { exact: true }).fill('Changed on purpose');
    await page.getByRole('button', { name: 'Save recipe' }).click();
    const replace = page.getByRole('dialog', { name: 'Replace the recipe?' });
    await expect(replace).toBeVisible();
    await replace.getByRole('button', { name: 'Replace' }).click();
    await expect(page.getByText('The recipe my-convection was replaced.')).toBeVisible();
    const replaced = (await (await request.get('/api/v1/composition-recipes/my-convection')).json()) as { description: string };
    expect(replaced.description).toBe('Changed on purpose');

    // A name that makes the identifier of a built-in example cannot replace it.
    await page.getByLabel('Name', { exact: true }).fill('ir plain 7 8 9');
    await expect(page.getByRole('button', { name: 'Save recipe' })).toBeDisabled();
    await expect(page.getByText('The identifier ir-plain-7-8-9 belongs to a built-in example. Choose another name.')).toBeVisible();

    // Delete, after a confirmation that can be cancelled.
    await page.getByLabel('Name', { exact: true }).fill('My convection');
    await page.getByRole('button', { name: 'Delete the recipe My convection' }).click();
    const confirm = page.getByRole('dialog', { name: 'Delete this recipe?' });
    await expect(confirm).toBeVisible();
    await confirm.getByRole('button', { name: 'Cancel' }).click();
    expect(((await (await request.get('/api/v1/composition-recipes')).json()) as { items: unknown[] }).items).toHaveLength(1);
    await page.getByRole('button', { name: 'Delete the recipe My convection' }).click();
    await page.getByRole('dialog', { name: 'Delete this recipe?' }).getByRole('button', { name: 'Delete' }).click();
    await expect(page.getByText(/The recipe My convection was deleted/)).toBeVisible();
    expect(((await (await request.get('/api/v1/composition-recipes')).json()) as { items: unknown[] }).items).toHaveLength(0);
    // The stored composition keeps its own copy of the recipe.
    expect(((await (await request.get(`/api/v1/products/${ids['scan-13.png'] ?? ''}/enhancements`)).json()) as { items: unknown[] }).items).toHaveLength(1);
  });
});
