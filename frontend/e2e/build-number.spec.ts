// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, test } from './fixtures';

test.use({ fullInterface: true });

/**
 * The build number is generated once into the binary (task 436): the interface shows the value the API returns,
 * at the foot of the menu, and not a number of its own.
 */
test('the foot of the menu shows the build number of the running binary', async ({ page, request }) => {
  const info = (await (await request.get('/api/v1/system/info')).json()) as { version: string; build: { number: number } };
  // A local build takes the next number of this computer, far past 1000; the workflow gives the number of its run.
  const given = process.env['SWR_BUILD_NUMBER'];
  if (given === undefined || given === '') expect(info.build.number).toBeGreaterThan(1000);
  else expect(info.build.number).toBe(Number(given));
  await page.goto('/');
  await expect(page.locator('.menu-user')).toContainText(`Version ${info.version}.${String(info.build.number)}`);
});
