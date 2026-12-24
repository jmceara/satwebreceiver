// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';

interface Series {
  readonly capacity: number;
  readonly series: readonly { readonly name: string; readonly kept: boolean }[];
  readonly leftOut: readonly { readonly name: string; readonly reason: string }[];
}

// This file saves the configuration, so it has a server of its own.
test.use({ serverTag: 'metrics-series' });

/** Task 425 against the real binary: the choice of the measurements is saved and applies without a restart. */
test('the administrator chooses the measurements of the metrics history', async ({ page }) => {
  test.setTimeout(60_000);
  const read = async () => (await (await page.request.get('/api/v1/metrics/series')).json()) as Series;
  await expect.poll(async () => (await read()).series.length, { timeout: 30_000 }).toBeGreaterThan(5);
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  await page.goto('/configuration?section=monitoring');
  await page.locator('label.switch', { hasText: 'Choose the measurements to keep' }).click();
  const box = page.locator('.metrics-series-choice');
  await expect(box.getByRole('status')).toContainText('of at most 96 chosen');
  const scan = await new AxeBuilder({ page }).include('.metrics-series-choice').analyze();
  expect(scan.violations).toEqual([]);
  // Everything but one group is unticked.
  const groups = box.getByRole('group');
  const names = await groups.locator('legend').allTextContents();
  expect(names).toContain('memory');
  for (const name of names.filter((entry) => entry !== 'memory')) {
    const ticked = groups.filter({ has: page.locator('legend', { hasText: new RegExp(`^${name}$`) }) }).locator('input:checked');
    while ((await ticked.count()) > 0) await ticked.first().click();
  }
  await page.setViewportSize({ width: 360, height: 740 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect
    .poll(async () => {
      const list = await read();
      return list.series.filter((entry) => entry.kept).every((entry) => entry.name.startsWith('memory.')) && list.leftOut.length > 0;
    }, { timeout: 30_000 })
    .toBe(true);
  const after = await read();
  expect(after.series.some((entry) => entry.kept)).toBe(true);
  expect(after.series.some((entry) => !entry.kept)).toBe(true);
  expect(after.leftOut.every((entry) => entry.reason === 'notSelected')).toBe(true);
  await page.reload();
  await expect(box.locator('input:checked').first()).toBeVisible();
  const logs = await (await page.request.get('/api/v1/logs?q=metrics%20history')).text();
  expect(logs).toContain('not selected in the configuration');
});
