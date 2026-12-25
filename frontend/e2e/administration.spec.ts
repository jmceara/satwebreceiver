// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, startAdvanced, test } from './fixtures';

/**
 * First access and administration (task 173) against the real binary: a new installation is open,
 * the first administrator is created from the browser on the station itself (no setup code is
 * needed from loopback), authentication then needs a sign-in, an administrator adds a user whose
 * first password must be replaced, and ending a session sends its user to the sign-in screen.
 * The setup code of the log (remote first access) is covered by the API tests: the binary's log is
 * not readable here and the browser is on the loopback address.
 */

// Creating the administrator turns authentication on for the whole server: a configuration of its own gives
// this spec its own worker and server, so the specs that run after it still find an open station.
test.use({ fullInterface: true, serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const ADMIN_PASSWORD = 'owner long password 1';
const FIRST_PASSWORD = 'first long password 1';
const OWN_PASSWORD = 'own long password 22';

test('a new installation is secured from the browser and its users and sessions are managed', async ({ page, browser, server }) => {
  test.setTimeout(120_000);

  // A new installation is open, and says so on every page.
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
  await expect(page.getByText('No administrator exists yet')).toBeVisible();
  await page.getByRole('link', { name: 'Create the administrator' }).click();

  // From the station itself no setup code is asked.
  await expect(page.getByRole('heading', { level: 2, name: 'Create the first administrator' })).toBeVisible();
  await expect(page.getByLabel(/^Setup code/)).toHaveCount(0);
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(ADMIN_PASSWORD);
  await page.getByLabel(/^Repeat the password/).fill(ADMIN_PASSWORD);
  await page.getByRole('button', { name: 'Create the administrator' }).click();

  // The administrator is signed in and the notice is gone.
  const account = page.locator('.menu-user');
  await expect(account).toContainText('owner');
  await expect(page.getByText('No administrator exists yet')).toHaveCount(0);
  // The users are the list beside the open one (task 333).
  const users = page.getByRole('list', { name: 'Administration' });
  await expect(users.getByRole('button', { name: /owner/ })).toBeVisible();

  // Authentication is active: the API needs a session now.
  const anonymous = await fetch(`${server.url}/api/v1/system/platform`);
  expect(anonymous.status).toBe(401);

  // Add a user whose first password must be replaced.
  await page.getByRole('button', { name: 'Add user' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel(/^User name/).fill('bia');
  await dialog.getByLabel('Role').selectOption('operator');
  await dialog.getByLabel(/^First password/).fill(FIRST_PASSWORD);
  await dialog.getByLabel(/^Repeat the password/).fill(FIRST_PASSWORD);
  await dialog.getByRole('button', { name: 'Add user' }).click();
  await expect(page.getByText('User bia was added.')).toBeVisible();
  await users.getByRole('button', { name: /bia/ }).click();
  await expect(page.getByRole('heading', { level: 2, name: 'bia' })).toBeVisible();
  await expect(page.getByRole('main').getByText('Must change password').first()).toBeVisible();

  // The new user signs in from another browser and has to choose a password first.
  const other = await browser.newContext();
  await startAdvanced(other);
  const biaPage = await other.newPage();
  await biaPage.goto(server.url);
  await expect(biaPage.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await biaPage.getByLabel(/^User name/).fill('bia');
  await biaPage.getByLabel(/^Password/).fill(FIRST_PASSWORD);
  await biaPage.getByRole('button', { name: 'Sign in' }).click();
  await expect(biaPage.getByRole('heading', { level: 1, name: 'Choose a new password' })).toBeVisible();
  await biaPage.getByLabel(/^Current password/).fill(FIRST_PASSWORD);
  await biaPage.getByLabel(/^New password/).fill(OWN_PASSWORD);
  await biaPage.getByLabel(/^Repeat the password/).fill(OWN_PASSWORD);
  await biaPage.getByRole('button', { name: 'Change password' }).click();
  await expect(biaPage.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
  // An operator has no Administration in the menu.
  await expect(biaPage.getByRole('link', { name: 'Administration' })).toHaveCount(0);

  // The administrator sees the session of bia (device and address) and ends it.
  await page.reload();
  await users.getByRole('button', { name: /bia/ }).click();
  await page.getByRole('tab', { name: 'Sessions' }).click();
  const biaSession = page.getByRole('tabpanel', { name: 'Sessions' }).getByRole('row').nth(1);
  await expect(biaSession).toContainText('127.0.0.1');
  await biaSession.getByRole('button', { name: /^End the session of bia/ }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'End session' }).click();
  await expect(page.getByText('The session of bia ended.')).toBeVisible();

  // The next request of bia ends at the sign-in screen, with the notice.
  await biaPage.reload();
  await expect(biaPage.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await biaPage.getByLabel(/^User name/).fill('bia');
  await biaPage.getByLabel(/^Password/).fill(OWN_PASSWORD);
  await biaPage.getByRole('button', { name: 'Sign in' }).click();
  await expect(biaPage.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();

  // The last administrator cannot be removed.
  await users.getByRole('button', { name: /owner/ }).click();
  await page.getByRole('tab', { name: 'Sessions' }).click();
  await expect(page.getByRole('tabpanel', { name: 'Sessions' }).getByText('This session')).toBeVisible();
  await page.getByRole('main').getByRole('button', { name: 'Delete', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect(page.getByText(/last enabled administrator cannot be disabled, demoted or removed/)).toBeVisible();

  // The administrator ends every other session; bia is sent to the sign-in screen again.
  await page.getByRole('button', { name: 'End every other session' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'End session' }).click();
  await expect(page.getByText('Every other session ended.')).toBeVisible();
  await biaPage.reload();
  await expect(biaPage.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await other.close();

  // The administrator signs out and back in.
  await account.click();
  await page.getByRole('region', { name: 'Account' }).getByRole('button', { name: 'Sign out', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(ADMIN_PASSWORD);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.locator('.menu-user')).toContainText('owner');
});
