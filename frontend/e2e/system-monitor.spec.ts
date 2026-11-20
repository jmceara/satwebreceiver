// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, test } from './fixtures';

/**
 * System Monitor served by the real binary (task 157): the measurements and the history of the
 * monitor of this station, drawn by uPlot on a canvas. Nothing is mocked.
 */
test.describe('System Monitor served by the real binary', () => {
  test('opens, lists the sections and draws a CPU chart from the history and the live channel', async ({ page }) => {
    await page.goto('/system-monitor');
    await expect(page.getByRole('heading', { level: 1, name: 'System Monitor' })).toBeVisible();
    for (const name of ['System', 'CPU', 'Memory', 'Temperature', 'Storage', 'Degradation level', 'Processing metrics']) {
      await expect(page.getByRole('heading', { level: 2, name, exact: true })).toBeVisible();
    }
    await expect(page.locator('.ts-chart[data-points]:not([data-points="0"])').first()).toBeVisible({ timeout: 30_000 });
  });
});
