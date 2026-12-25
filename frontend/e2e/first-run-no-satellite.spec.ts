// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';

/** The first run where no satellite can be received (task 440): it says so and leads to the Advanced mode. */

test.use({
  serverTag: 'first-run-no-satellite',
  // London.
  serverConfig: { schemaVersion: 1, antenna: { station: { latitude: 51.51, longitude: -0.13 } } },
});

test('leads to the Advanced mode, after the question', async ({ page }) => {
  await page.goto('/simple');
  await expect(page.getByText('No satellite this application can receive today is in your sky')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Continue' })).toBeDisabled();
  const link = page.getByRole('button', { name: 'Advanced mode' });
  for (const width of [360, 390, 820, 1440]) {
    await page.setViewportSize({ width, height: 844 });
    await expect(link).toBeInViewport();
    expect(await layoutProblems(page)).toEqual([]);
  }
  expect((await new AxeBuilder({ page }).analyze()).violations.map(({ id }) => id)).toEqual([]);
  await link.click();
  await page.getByRole('button', { name: 'Stay in Simple mode' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Which satellite?');
  await expect(link).toBeFocused();
  await link.click();
  await page.getByRole('button', { name: 'Turn on Advanced mode' }).click();
  await expect(page).not.toHaveURL(/\/simple/);
});
