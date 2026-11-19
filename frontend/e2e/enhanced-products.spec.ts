// SPDX-License-Identifier: GPL-3.0-or-later

import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * The automatic enhanced products (task 249) through the real binary. The file is one of the easy mode
 * of task 252 (the false colour on, mesoscale 2 off, no rules): the master switch and the default rules
 * follow it. The runner's counters are measured; the panel under Configuration → Images shows the state
 * and the rules, switches a rule off and on, and, in the Advanced mode, edits a rule, previews it,
 * counts a back-fill and refuses a rule that cannot run. (An image reaches the runner only through a
 * reception: the products made from real scans are covered by the Image Manager tests and the
 * acceptance test over the 40-minute capture.)
 */
test.describe.configure({ mode: 'serial' });
test.use({
  serverConfig: {
    schemaVersion: 1,
    images: { colourFalseColour: true, colourInfrared: false, colourRegionM2: false, colourWaitMinutes: 3 },
  },
});

/** A switch as a person uses it: a click on its label (the knob covers the native checkbox). */
const flip = (page: Page, name: string) => page.locator('label.switch', { hasText: name }).click();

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
  problem: unknown;
}

test('the easy mode of the file is migrated to the master switch and the default rules', async ({ request }) => {
  const state = (await (await request.get('/api/v1/images/enhanced-products')).json()) as {
    enabled: boolean;
    running: boolean;
    rules: RuleBody[];
  };
  expect(state.enabled).toBe(true);
  expect(state.running).toBe(true);
  expect(state.rules).toHaveLength(14);
  const fc = state.rules.find((rule) => rule.id === 'fc');
  expect(fc).toMatchObject({ enabled: true, regions: ['FD', 'M1'], waitMinutes: 3, problem: null });
  expect(state.rules.find((rule) => rule.id === 'ch13-enhanced')?.enabled).toBe(false);
  expect(state.rules.every((rule) => rule.problem === null)).toBe(true);
  await expect
    .poll(async () => {
      const snapshot = (await (await request.get('/api/v1/monitor/snapshot')).json()) as { measurements: Measurement[] };
      return snapshot.measurements.filter((m) => m.name.startsWith('images.colour.')).length;
    })
    .toBe(6);
  const products = (await (await request.get('/api/v1/products?type=enhanced&limit=5')).json()) as { items: unknown[] };
  expect(products.items).toHaveLength(0);
});

test('the Simple mode shows the master switch, the state and switches a rule off and on', async ({ page, request }) => {
  await page.goto('/configuration?section=images');
  await expect(page.getByRole('switch', { name: 'Colour images like Goestools' })).toBeChecked();
  await expect(page.getByRole('switch', { name: 'False colour images (easy mode)' })).toHaveCount(0);
  await expect(page.getByTestId('enhanced-products-state')).toContainText('rules make their products');
  await expect(page.getByTestId('enhanced-products-counters')).toBeVisible();
  const rules = page.getByTestId('enhanced-products-rules');
  await expect(rules.getByText('False colour (FC)', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Edit' })).toHaveCount(0);
  const fcSwitch = page.getByRole('switch', { name: 'Rule False colour (FC) on' });
  await expect(fcSwitch).toBeChecked();
  await flip(page, 'Rule False colour (FC) on');
  await expect(fcSwitch).not.toBeChecked();
  const off = (await (await request.get('/api/v1/images/enhanced-products')).json()) as { rules: RuleBody[] };
  expect(off.rules.find((rule) => rule.id === 'fc')?.enabled).toBe(false);
  await flip(page, 'Rule False colour (FC) on');
  await expect(fcSwitch).toBeChecked();
});

test('the Advanced mode edits, previews and back-fills a rule and refuses one that cannot run', async ({ page, request }) => {
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  await page.goto('/configuration?section=images');
  const row = page.locator('tr[data-rule="ch13-enhanced"]');
  await row.getByRole('button', { name: 'Edit' }).click();
  const dialog = page.getByRole('dialog', { name: 'Edit the rule' });
  await dialog.getByRole('checkbox', { name: 'Latitude and longitude grid' }).check();
  await dialog.getByRole('button', { name: 'Preview on a recent image' }).click();
  await expect(dialog.getByText('No product of the last seven days is selected by this rule.')).toBeVisible();
  await dialog.getByRole('button', { name: 'Save the rule' }).click();
  await expect(dialog).toBeHidden();
  const saved = (await (await request.get('/api/v1/images/enhanced-products')).json()) as {
    rules: (RuleBody & { overlay: { grid: boolean } })[];
  };
  expect(saved.rules.find((rule) => rule.id === 'ch13-enhanced')?.overlay.grid).toBe(true);

  await row.getByRole('button', { name: 'Back-fill' }).click();
  const backfill = page.getByRole('dialog', { name: /Back-fill/ });
  await backfill.getByRole('button', { name: 'Count the images' }).click();
  await expect(backfill.getByTestId('enhanced-products-count')).toHaveText('0 images would be worked on.');
  await expect(backfill.getByRole('button', { name: 'Start the back-fill' })).toBeDisabled();
  await backfill.getByRole('button', { name: 'Cancel' }).click();

  await page.getByRole('button', { name: 'Add a rule' }).click();
  const added = page.getByRole('dialog', { name: 'New rule' });
  await added.getByRole('textbox', { name: /Identifier/ }).fill('broken');
  await added.getByRole('textbox', { name: /^Name/ }).fill('Broken');
  await added.getByLabel('Colour table').selectOption({ label: 'Other steps (JSON)' });
  await added.getByRole('textbox', { name: 'Steps' }).fill('[{"id": "no-such-operation"}]');
  await added.getByRole('button', { name: 'Save the rule' }).click();
  await expect(added.getByText(/recipe.steps: step 1: unknown operation/)).toBeVisible();
  await added.getByRole('button', { name: 'Cancel' }).click();
});

test('the panel fits a phone', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await page.goto('/configuration?section=images');
  await expect(page.getByTestId('enhanced-products-counters')).toBeVisible();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});
