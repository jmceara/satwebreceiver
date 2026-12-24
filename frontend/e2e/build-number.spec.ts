// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, test } from './fixtures';

/**
 * The build number is generated once into the binary (task 436): the interface shows the value the API returns,
 * in the menu footer, and not a number of its own.
 */
test('the menu footer shows the build number of the running binary', async ({ page, request }) => {
  const info = (await (await request.get('/api/v1/system/info')).json()) as { version: string; build: { number: number } };
  expect(info.build.number).toBeGreaterThan(1000);
  await page.goto('/');
  await expect(page.locator('.version-chip').first()).toHaveText(`Version ${info.version}.${String(info.build.number)}`);
});
