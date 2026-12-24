// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';

/**
 * The "Add missing built-in rules" action of the Enhanced Product Rules screen (task 398) through the
 * real binary. The station file is an old one: it saved only two rules, one built-in the owner edited
 * (renamed and switched off) and one of the owner's own. Every other built-in is missing. Synthetic
 * configuration, no reception involved.
 */
test.describe.configure({ mode: 'serial' });
test.use({
  serverTag: 'add-missing-built-in-rules',
  serverConfig: {
    schemaVersion: 1,
    images: {
      enhancedProducts: true,
      enhancementRules: {
        'ch13-enhanced': {
          name: 'My infrared 13',
          enabled: false,
          kind: 'enhanced',
          channels: ['13'],
          recipe: { type: 'chain', steps: [{ id: 'invert' }] },
        },
        mine: {
          name: 'Owner rule',
          enabled: true,
          kind: 'enhanced',
          channels: ['07'],
          recipe: { type: 'chain', steps: [{ id: 'invert' }] },
        },
      },
    },
  },
});

interface Rule {
  id: string;
  name: string;
  enabled: boolean;
}

test('Configuration → Images shows the missing built-in rules and the action, in both modes and at three widths', async ({ page, request }) => {
  const before = (await (await request.get('/api/v1/images/enhanced-products')).json()) as { missingBuiltIn: unknown[] };
  const missing = before.missingBuiltIn.length;
  expect(missing).toBeGreaterThanOrEqual(19);
  for (const mode of ['simple', 'advanced']) {
    await page.addInitScript((value) => {
      window.localStorage.setItem('swr.interfaceMode', value);
    }, mode);
    for (const [width, height] of [[1440, 900], [820, 1100], [390, 844]] as const) {
      await page.setViewportSize({ width, height });
      await page.goto('/configuration?section=images');
      const notice = page.getByTestId('missing-built-in-notice');
      await expect(notice).toContainText(`${String(missing)} built-in automatic rules are missing`);
      const button = page.getByRole('button', { name: `Add ${String(missing)} missing built-in rules` });
      await expect(button).toBeVisible();
      await button.scrollIntoViewIfNeeded();
      await page.screenshot({ path: `test-results/config-images-${mode}-${String(width)}.png` });
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations, `${mode} ${String(width)}`).toEqual([]);
    }
  }
});

test('adds only the missing built-ins, lists them first and keeps the owner rules', async ({ page, request }) => {
  const before = (await (await request.get('/api/v1/images/enhanced-products')).json()) as {
    enabled: boolean;
    rules: Rule[];
    missingBuiltIn: { id: string }[];
  };
  expect(before.rules.map((rule) => rule.id).sort()).toEqual(['ch13-enhanced', 'mine']);
  const missing = before.missingBuiltIn.length;
  expect(missing).toBeGreaterThanOrEqual(19);

  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  await page.goto('/enhanced-product-rules');
  const button = page.getByRole('button', { name: `Add ${String(missing)} missing built-in rules` });
  await expect(button).toBeEnabled();
  await page.screenshot({ path: 'test-results/add-missing-before.png', fullPage: true });
  await button.click();
  const dialog = page.getByRole('dialog', { name: 'Add the missing built-in rules?' });
  await expect(dialog.getByTestId('add-missing-names').getByRole('listitem')).toHaveCount(missing);
  await expect(dialog.getByText('False colour (FC)', { exact: true })).toBeVisible();
  await page.screenshot({ path: 'test-results/add-missing-confirm.png' });
  await dialog.getByRole('button', { name: 'Add the rules' }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText(/^Added: /)).toBeVisible();

  const after = (await (await request.get('/api/v1/images/enhanced-products')).json()) as {
    enabled: boolean;
    rules: Rule[];
    missingBuiltIn: unknown[];
  };
  expect(after.rules).toHaveLength(2 + missing);
  expect(after.missingBuiltIn).toHaveLength(0);
  expect(after.enabled).toBe(before.enabled);
  expect(after.rules.find((rule) => rule.id === 'ch13-enhanced')).toMatchObject({ name: 'My infrared 13', enabled: false });
  expect(after.rules.find((rule) => rule.id === 'mine')).toMatchObject({ name: 'Owner rule', enabled: true });

  // The screen refreshed: the action is off with its note, and the new rules are listed.
  await expect(page.getByRole('button', { name: /missing built-in rule/ })).toBeDisabled();
  await expect(page.getByText('No built-in rule is missing: this station has them all.')).toBeVisible();
  await expect(page.getByText('False colour (FC)').first()).toBeVisible();
  await page.screenshot({ path: 'test-results/add-missing-after.png', fullPage: true });
});

test('is not offered in the Simple mode', async ({ page }) => {
  await page.goto('/enhanced-product-rules');
  await expect(page.getByRole('heading', { name: 'Enhanced Product Rules' }).first()).toBeVisible();
  await expect(page.getByRole('button', { name: /missing built-in rule/ })).toHaveCount(0);
});
