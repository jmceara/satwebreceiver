// SPDX-License-Identifier: GPL-3.0-or-later

import type { APIRequestContext } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * The animation of the built-in rules (task 400) through the real binary and the Enhanced Product Rules
 * screen. The station file is one from before the task: channel 07 is the built-in exactly as it was shipped
 * (no animation), channel 08 is a built-in the owner renamed, and one rule is the owner's own. Add missing
 * built-in rules adds the rest with the animation on, offers the animation to channel 07 only (the unedited one)
 * and leaves the other two as they are. Synthetic configuration, no reception involved.
 */
test.describe.configure({ mode: 'serial' });
const BUILT_IN_07 = {
  name: 'Channel 07 enhanced',
  enabled: true,
  kind: 'enhanced',
  regions: ['FD', 'M1', 'M2'],
  channels: ['7'],
  recipe: { type: 'chain', steps: [{ id: 'gradient', parameters: { preset: 'goestools-ch07' } }] },
  overlay: { borders: true, states: true, grid: false, colour: 'white' },
};
test.use({
  serverTag: 'add-animation-built-in-rules',
  serverConfig: {
    schemaVersion: 1,
    images: {
      enhancedProducts: true,
      enhancementRules: {
        'ch07-enhanced': BUILT_IN_07,
        'ch08-enhanced': { ...BUILT_IN_07, name: 'My water vapour', channels: ['8'], recipe: { type: 'chain', steps: [{ id: 'invert' }] } },
        mine: { name: 'Owner rule', enabled: true, kind: 'enhanced', channels: ['09'], recipe: { type: 'chain', steps: [{ id: 'invert' }] } },
      },
    },
  },
});

interface Rule {
  id: string;
  name: string;
  animationFrames?: number;
}

const rulesOf = async (request: APIRequestContext) =>
  (await (await request.get('/api/v1/images/enhanced-products')).json()) as {
    rules: Rule[];
    missingBuiltIn: { id: string }[];
    animationUpgradable: { id: string }[];
  };

test('adds the missing rules with the animation and turns it on only in the unedited built-in', async ({ page, request }) => {
  const before = await rulesOf(request);
  expect(before.animationUpgradable.map((rule) => rule.id)).toEqual(['ch07-enhanced']);
  const missing = before.missingBuiltIn.length;
  expect(missing).toBe(22);

  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  await page.goto('/enhanced-product-rules');
  await page.getByRole('button', { name: `Add ${String(missing)} missing built-in rules` }).click();
  const dialog = page.getByRole('dialog', { name: 'Add the missing built-in rules?' });
  await expect(dialog.getByText(/The rules added make an animation/)).toBeVisible();
  const also = dialog.getByRole('checkbox', { name: 'Also turn on the animation of 1 unedited built-in rule' });
  await expect(also).toBeChecked();
  await expect(dialog.getByTestId('animation-upgradable-names')).toHaveText('Channel 07 enhanced');
  await page.screenshot({ path: 'test-results/add-animation-confirm.png' });
  await dialog.getByRole('button', { name: 'Add the rules' }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText(/The animation is on for 1 built-in rule\./)).toBeVisible();

  const after = await rulesOf(request);
  const frames = (id: string) => after.rules.find((rule) => rule.id === id)?.animationFrames ?? 0;
  expect(after.rules).toHaveLength(3 + missing);
  expect(frames('ch07-enhanced')).toBe(24);
  expect(frames('fc')).toBe(24);
  expect(frames('ch08-enhanced')).toBe(0);
  expect(after.rules.find((rule) => rule.id === 'ch08-enhanced')?.name).toBe('My water vapour');
  expect(frames('mine')).toBe(0);
  expect(after.animationUpgradable).toHaveLength(0);
  await expect(page.getByText('No built-in rule is missing: this station has them all.')).toBeVisible();
});
