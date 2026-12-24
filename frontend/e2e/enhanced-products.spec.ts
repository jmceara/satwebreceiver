// SPDX-License-Identifier: GPL-3.0-or-later

import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * The automatic enhanced products (task 249) through the real binary, on the screens of task 340: the state
 * and the counters stay in Configuration → Images, the rules are the Enhanced Product Rules screen. The file
 * is one of the easy mode of task 252 (the false colour on, mesoscale 2 off, no rules): the master switch and
 * the default rules follow it. The default rules carry the animation and the new installation selects the
 * Animations group of the public gallery (task 400). The runner's counters are measured; the screen switches a
 * rule off and on and, in the Advanced mode, edits a rule, previews it, counts a back-fill and refuses a rule
 * that cannot run. (An image reaches the runner only through a reception: the products made from real scans
 * are covered by the Image Manager tests and the acceptance test over the 40-minute capture.)
 */
test.describe.configure({ mode: 'serial' });
test.use({
  serverConfig: {
    schemaVersion: 1,
    images: { colourFalseColour: true, colourInfrared: false, colourRegionM2: false, colourWaitMinutes: 3 },
  },
});

const advanced = (page: Page) =>
  page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });

interface Measurement {
  name: string;
  value: number | string | null;
  provenance: string;
}

interface RuleBody {
  id: string;
  enabled: boolean;
  regions: string[];
  waitMinutes: number;
  animationFrames?: number;
  animationFrameMs?: number;
  problem: unknown;
}

test('the easy mode of the file is migrated to the master switch and the default rules, with the animation on', async ({ request }) => {
  const state = (await (await request.get('/api/v1/images/enhanced-products')).json()) as {
    enabled: boolean;
    running: boolean;
    rules: RuleBody[];
    missingBuiltIn: unknown[];
    animationUpgradable: unknown[];
  };
  expect(state.enabled).toBe(true);
  expect(state.running).toBe(true);
  expect(state.rules).toHaveLength(20);
  const fc = state.rules.find((rule) => rule.id === 'fc');
  expect(fc).toMatchObject({ enabled: true, regions: ['FD', 'M1'], waitMinutes: 3, problem: null });
  expect(state.rules.find((rule) => rule.id === 'ch13-enhanced')?.enabled).toBe(false);
  expect(state.rules.every((rule) => rule.problem === null)).toBe(true);
  // Every built-in rule asks for the animation (24 frames of 500 ms), and nothing is left to add or turn on.
  expect(state.rules.every((rule) => rule.animationFrames === 24 && rule.animationFrameMs === 500)).toBe(true);
  expect(state.missingBuiltIn).toHaveLength(0);
  expect(state.animationUpgradable).toHaveLength(0);
  await expect
    .poll(async () => {
      const snapshot = (await (await request.get('/api/v1/monitor/snapshot')).json()) as { measurements: Measurement[] };
      return snapshot.measurements.filter((m) => m.name.startsWith('images.colour.')).length;
    })
    .toBe(6);
  const products = (await (await request.get('/api/v1/products?type=enhanced&limit=5')).json()) as { items: unknown[] };
  expect(products.items).toHaveLength(0);
});

test('a new installation has the Animations group of the public gallery selected, and the gallery off', async ({ request }) => {
  const stored = (await (await request.get('/api/v1/config')).json()) as {
    settings: { images: { publicGallery: { enabled: boolean; products: string[] } } };
  };
  const gallery = stored.settings.images.publicGallery;
  expect(gallery.enabled).toBe(false);
  expect(gallery.products).toHaveLength(20);
  expect(gallery.products.every((selector) => selector.startsWith('animation:'))).toBe(true);
  expect(gallery.products).toContain('animation:fc');
});

test('Configuration shows the Animations group of the public gallery selected on a new installation', async ({ page }) => {
  await page.goto('/configuration?section=images');
  const group = page.getByRole('group', { name: 'Animations' });
  await group.scrollIntoViewIfNeeded();
  await expect(group.getByRole('checkbox')).toHaveCount(20);
  await expect(group.getByRole('checkbox', { checked: true })).toHaveCount(20);
  await page.screenshot({ path: 'test-results/animations-default.png' });
});

test('Configuration shows the state and the counters and points to the rules screen', async ({ page }) => {
  await page.goto('/configuration?section=images');
  await expect(page.getByRole('switch', { name: 'Colour images like Goestools' })).toBeChecked();
  await expect(page.getByRole('switch', { name: 'False colour images (easy mode)' })).toHaveCount(0);
  await expect(page.getByTestId('enhanced-products-state')).toContainText('1 rule makes its products');
  await expect(page.getByTestId('enhanced-products-counters')).toBeVisible();
  await expect(page.getByTestId('enhanced-products-moved')).toContainText('The 20 rules are not edited here any more');
  await expect(page.getByRole('button', { name: 'Edit' })).toHaveCount(0);
});

test('the rules screen switches a rule off and on in the Simple mode', async ({ page, request }) => {
  await page.goto('/enhanced-product-rules/fc');
  const rules = async () =>
    ((await (await request.get('/api/v1/images/enhanced-products')).json()) as { rules: RuleBody[] }).rules;
  expect((await rules()).find((rule) => rule.id === 'fc')?.enabled).toBe(true);
  await page.getByRole('button', { name: 'Switch off' }).first().click();
  await expect.poll(async () => (await rules()).find((rule) => rule.id === 'fc')?.enabled).toBe(false);
  await page.getByRole('button', { name: 'Switch on' }).first().click();
  await expect.poll(async () => (await rules()).find((rule) => rule.id === 'fc')?.enabled).toBe(true);
});

test('the Advanced mode edits, previews and back-fills a rule and refuses one that cannot run', async ({ page, request }) => {
  await advanced(page);
  await page.goto('/enhanced-product-rules/ch13-enhanced');
  await page.getByRole('tab', { name: 'Settings' }).click();
  // The animation is on in a built-in rule (task 400): 24 frames in the Animation group.
  await page.getByRole('button', { name: 'Animation', exact: true }).click();
  await expect(page.getByRole('textbox', { name: /Animation frames/ }).first()).toHaveValue('24');
  await page.getByRole('button', { name: 'Map layers and legend' }).click();
  await page.locator('label.switch', { hasText: 'Latitude and longitude grid' }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect
    .poll(async () => {
      const saved = (await (await request.get('/api/v1/images/enhanced-products')).json()) as {
        rules: (RuleBody & { overlay: { grid: boolean } })[];
      };
      return saved.rules.find((rule) => rule.id === 'ch13-enhanced')?.overlay.grid;
    })
    .toBe(true);

  await page.getByRole('tab', { name: 'Preview' }).click();
  await page.getByRole('button', { name: 'Preview on a recent image' }).first().click();
  await expect(page.getByText('No product of the last seven days is selected by this rule.')).toBeVisible();

  await page.getByRole('tab', { name: 'Overview' }).click();
  await page.getByRole('button', { name: 'Back-fill' }).first().click();
  const backfill = page.getByRole('dialog', { name: /Back-fill/ });
  await backfill.getByRole('button', { name: 'Count the images' }).click();
  await expect(backfill.getByTestId('enhanced-products-count')).toHaveText('0 images would be worked on.');
  await expect(backfill.getByRole('button', { name: 'Start the back-fill' })).toBeDisabled();
  await backfill.getByRole('button', { name: 'Cancel' }).click();

  await page.goto('/enhanced-product-rules');
  await page.getByRole('button', { name: 'New rule' }).click();
  const added = page.getByRole('dialog', { name: 'New rule' });
  await added.getByRole('textbox', { name: /Identifier/ }).fill('broken');
  await added.getByRole('textbox', { name: /^Name/ }).fill('Broken');
  await added.getByLabel('Colour table').selectOption({ label: 'Other steps (JSON)' });
  await added.getByRole('textbox', { name: 'Steps' }).fill('[{"id": "no-such-operation"}]');
  await added.getByRole('button', { name: 'Save the rule' }).click();
  await expect(added.getByText(/recipe.steps: step 1: unknown operation/)).toBeVisible();
  await added.getByRole('button', { name: 'Cancel' }).click();
});

test('the screen fits a phone', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await page.goto('/configuration?section=images');
  await expect(page.getByTestId('enhanced-products-counters')).toBeVisible();
  let overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  await page.goto('/enhanced-product-rules');
  await expect(page.getByRole('heading', { name: 'Enhanced Product Rules' }).first()).toBeVisible();
  overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});
