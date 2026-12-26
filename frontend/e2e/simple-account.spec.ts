// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';

/** Settings of the Simple mode: the notice of a station without administrator, and the way out of the account. */

// Creating the administrator turns authentication on for the whole server: a server of its own.
test.use({ serverTag: 'simple-account' });

const PASSWORD = 'owner long password 1';

test('says that the station is open, and signs out once it has an administrator', async ({ page }) => {
  test.setTimeout(90_000);
  const audit = async () => {
    for (const width of [360, 390, 820, 1440]) {
      await page.setViewportSize({ width, height: 844 });
      expect(await layoutProblems(page), String(width)).toEqual([]);
    }
    expect((await new AxeBuilder({ page }).analyze()).violations.map(({ id }) => id)).toEqual([]);
  };
  const notice = page.getByText('Anyone on your network can change this station');
  const signOut = page.getByRole('main').getByRole('button', { name: /^Sign out/ });

  await page.goto('/simple/settings');
  await expect(notice).toBeVisible();
  await expect(signOut).toHaveCount(0);
  await audit();
  await page.getByRole('link', { name: 'Create the password' }).click();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(PASSWORD);
  await page.getByLabel(/^Repeat the password/).fill(PASSWORD);
  await page.getByRole('button', { name: 'Create the administrator' }).click();
  await expect(page.locator('.menu-user')).toContainText('owner');

  await page.goto('/simple/settings');
  await expect(signOut).toContainText('You are signed in as owner');
  await expect(notice).toHaveCount(0);
  await audit();

  // A refused sign-out says so and keeps the person where they are.
  await page.route('**/api/v1/auth/sign-out', (route) => route.abort());
  await signOut.click();
  await expect(page.getByRole('alert').filter({ hasText: 'Could not sign out' })).toBeVisible();
  await page.unroute('**/api/v1/auth/sign-out');
  await signOut.click();
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
});
