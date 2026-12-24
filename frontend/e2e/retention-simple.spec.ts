// SPDX-License-Identifier: GPL-3.0-or-later

import { existsSync, mkdirSync, utimesSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { IMAGES, writeFixtureStore } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'retention-simple' });

/**
 * The Simple retention choices (task 257) against the real binary: *Delete files that are not
 * images* on a store holding images, EMWIN text and DCS shows what it would delete, deletes nothing
 * until the person confirms, and then removes only the files that are not images. The choice is an
 * ordinary policy, visible in the Advanced mode.
 */

test.describe.configure({ mode: 'serial' });

const DIRECTORY = ['products', 'goes-19', '2026', '11', '14'];
const NON_IMAGES = [
  ['emwin-text', 'afdbox.txt'],
  ['emwin-text', 'rwrbox.txt'],
  ['emwin-text', 'zfpbox.txt'],
  ['unhandled-dcs', 'dcs-0001.dcs'],
  ['unhandled-dcs', 'dcs-0002.dcs'],
] as const;

/** A day ago: the retention never touches a file stored in the last minutes. */
const LONG_AGO = new Date(Date.now() - 86_400_000);

function writeNonImages(dataDir: string): string[] {
  const written: string[] = [];
  for (const [kind, name] of NON_IMAGES) {
    const directory = join(dataDir, ...DIRECTORY, kind);
    mkdirSync(directory, { recursive: true });
    const file = join(directory, name);
    writeFileSync(file, `synthetic ${kind} file ${name}\n`);
    utimesSync(file, LONG_AGO, LONG_AGO);
    written.push(file);
  }
  return written;
}

interface Held {
  policies: { id: string; enabled: boolean; action: string; productTypes: string[] }[];
}
interface RunPage {
  total: number;
  items: { policyId: string; outcome: string; filesRemoved: number }[];
}

/** A switch as a person uses it: a click on its label (the knob covers the native checkbox). */
const flip = (page: Page, name: string) =>
  page.locator('label.switch').filter({ has: page.getByRole('switch', { name, exact: true }) }).click();

test('deletes only the files that are not images, after the preview and the confirmation', async ({ page, request, server }) => {
  writeFixtureStore(server.dataDir);
  const nonImages = writeNonImages(server.dataDir);
  const reindex = await request.post('/api/v1/products/reindex', { headers: { Origin: server.url } });
  expect(reindex.status()).toBe(202);
  await expect.poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state).toBe('finished');

  await page.goto('/configuration?section=storage');
  await expect(page.getByRole('heading', { name: 'Cleaning up stored files' })).toBeVisible();
  await expect(page.getByText('New files that are not images are no longer stored; this cleans what was stored before.')).toBeVisible();
  const choice = page.getByRole('switch', { name: 'Delete files that are not images' });
  await expect(choice).not.toBeChecked();
  await expect(choice).toBeEnabled();

  // Switching it on shows what it would delete; the files are all still there.
  await flip(page, 'Delete files that are not images');
  await expect(page.getByText('This would delete 5 files', { exact: false })).toBeVisible();
  for (const file of nonImages) expect(existsSync(file)).toBe(true);
  await expect(page.getByRole('button', { name: 'Delete now' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Keep deleting automatically' })).toBeVisible();
  const held = (await (await request.get('/api/v1/storage/retention')).json()) as Held;
  // The policies of the automatic composites are of the station; the choice added only its own, still off.
  expect(held.policies.filter((policy) => !policy.id.startsWith('composite-')).map((policy) => [policy.id, policy.enabled])).toEqual([['simple-non-images', false]]);
  const runsBefore = (await (await request.get('/api/v1/storage/retention/runs')).json()) as RunPage;
  expect(runsBefore.total).toBe(0);

  // The confirmation: only now are the files removed.
  await page.getByRole('button', { name: 'Delete now' }).click();
  await expect(page.getByText('Deleted 5 files', { exact: false })).toBeVisible({ timeout: 30_000 });
  await expect.poll(() => nonImages.filter((file) => existsSync(file)).length).toBe(0);
  // Every image is still there.
  for (let n = 0; n < IMAGES; n += 1) {
    expect(existsSync(join(server.dataDir, ...DIRECTORY, 'image-abi', `fixture-${String(n).padStart(2, '0')}.png`))).toBe(true);
  }
  // Once the run ended the choice was switched off again: it was a one-time cleaning.
  await expect(page.getByRole('switch', { name: 'Delete files that are not images' })).not.toBeChecked();
  const after = (await (await request.get('/api/v1/storage/retention')).json()) as Held;
  const own = after.policies.find((policy) => policy.id === 'simple-non-images');
  expect(own).toMatchObject({
    id: 'simple-non-images',
    enabled: false,
    action: 'delete',
    productTypes: expect.arrayContaining(['emwin-text', 'unhandled-dcs']),
  });
  expect(own?.productTypes).not.toContain('image-abi');
  const runs = (await (await request.get('/api/v1/storage/retention/runs')).json()) as RunPage;
  expect(runs.items[0]).toMatchObject({ policyId: 'simple-non-images', outcome: 'completed', filesRemoved: 5 });

  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations).toEqual([]);
});

test('fits a phone screen of 360 px without a horizontal scroll and without accessibility violations', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await page.goto('/configuration?section=storage');
  await expect(page.getByRole('switch', { name: 'Keep at most' })).toBeVisible();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations).toEqual([]);
});

test('lists the choice as an ordinary policy in the Retention Policies screen, whose settings are lists and drop-downs', async ({ page }) => {
  // The policies are edited in the Retention Policies screen since task 339, an Advanced screen.
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
    window.localStorage.setItem('swr.layoutStyle', 'list-detail');
  });
  await page.goto('/retention-policies');
  await expect(page.locator('[data-style="list-detail"]').getByText('Delete files that are not images').first()).toBeVisible();
  await page.goto('/retention-policies/simple-non-images');
  await expect(page.getByText(/^Delete received files of any satellite, types .*EMWIN text.*, older than 5 minutes, checked every 1 hour\.$/)).toBeVisible();
  await page.getByRole('tab', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Files it acts on' }).click();
  await expect(page.getByRole('checkbox', { name: /EMWIN text/ })).toBeChecked();
  await expect(page.getByRole('checkbox', { name: 'DCS', exact: true })).toBeChecked();
  await expect(page.getByRole('checkbox', { name: 'All types' })).not.toBeChecked();
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations).toEqual([]);
});

test('the Retention Policies screen fits a phone of 360 px at every level, with touch-sized checkboxes', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  const audit = async (label: string) => {
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow, `${label}: horizontal scroll`).toBeLessThanOrEqual(0);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations, label).toEqual([]);
  };
  // Automatic layout on a phone: levels.
  await page.goto('/retention-policies');
  await expect(page.locator('[data-style="levels"] [data-level="0"]')).toBeVisible();
  await audit('list');
  await page.goto('/retention-policies/simple-non-images/settings');
  await expect(page.locator('[data-style="levels"] [data-level="2"]')).toBeVisible();
  await audit('settings');
  await page.getByRole('button', { name: /^Files it acts on/ }).click();
  await expect(page.getByRole('checkbox', { name: /EMWIN text/ })).toBeVisible();
  await audit('group of the files');
  // Each checkbox is taken by its label, at least 44 px high.
  const heights = await page.locator('.detail-settings label.kind-option').evaluateAll((labels) => labels.map((label) => Math.round(label.getBoundingClientRect().height)));
  expect(heights.length).toBeGreaterThan(0);
  expect(heights.filter((height) => height < 44), 'checkbox labels lower than 44 px').toEqual([]);
});
