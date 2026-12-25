// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, startAdvanced, test } from './fixtures';

/**
 * The interface preferences of a person (task 407, ADR-044) against the real binary: a choice made on one
 * device appears on another after sign-in; two devices that change different choices are joined; the
 * administrator default applies to a person without a choice and to the sign-in screen; nobody reads another
 * person's document; the first paint has the theme; and the choices are usable on a computer, a tablet and a phone.
 */

// Creating the administrator turns authentication on for the whole server: a tag gives this spec a server of its own.
test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'ui-preferences', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const ADMIN_PASSWORD = 'owner long password 1';
const BIA_PASSWORD = 'bia long password 123';

interface Answer {
  readonly revision: number | null;
  readonly preferences: Record<string, unknown> | null;
  readonly defaults: Record<string, string>;
}

async function preferencesOf(page: Page): Promise<Answer> {
  return page.evaluate(async () => {
    const response = await fetch('/api/v1/preferences/ui');
    return (await response.json()) as Answer;
  });
}

async function signIn(page: Page, name: string, password: string) {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await page.getByLabel(/^User name/).fill(name);
  await page.getByLabel(/^Password/).fill(password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
}

async function theme(page: Page): Promise<string | null> {
  return page.evaluate(() => document.documentElement.getAttribute('data-theme'));
}

test('a choice follows the person to another device, two devices are joined, and the administrator default applies', async ({
  page,
  browser,
}) => {
  test.setTimeout(150_000);

  // ---- the administrator is created from the station itself ----
  await page.goto('/');
  await page.getByRole('link', { name: 'Create the administrator' }).click();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(ADMIN_PASSWORD);
  await page.getByLabel(/^Repeat the password/).fill(ADMIN_PASSWORD);
  await page.getByRole('button', { name: 'Create the administrator' }).click();
  await expect(page.locator('.menu-user')).toContainText('owner');

  // Before any choice nothing is stored for the person.
  const first = await preferencesOf(page);
  expect(first.revision).toBe(0);
  expect(first.preferences).toBeNull();
  expect(first.defaults['theme']).toBe('light');

  // ---- the person's own choice, on device A ----
  await page.goto('/configuration?section=general');
  await expect(page.getByText('My interface', { exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: 'Use the station default (Widgets and story)' })).toBeAttached();
  await page.getByLabel('Theme', { exact: true }).selectOption('dark');
  await expect.poll(() => theme(page)).toBe('dark');
  await expect(page.getByText(/Saved on the station/)).toBeVisible({ timeout: 15_000 });
  const saved = await preferencesOf(page);
  expect(saved.revision).toBe(1);
  expect(saved.preferences).toMatchObject({ schemaVersion: 1, theme: 'dark' });

  // The first paint after a reload already has the theme (theme-init.js reads the browser copy).
  await page.reload({ waitUntil: 'domcontentloaded' });
  expect(await theme(page)).toBe('dark');
  await expect(page.getByLabel('Theme', { exact: true })).toHaveValue('dark');

  // ---- device B: another browser, the same person ----
  const other = await browser.newContext();
  await startAdvanced(other);
  const deviceB = await other.newPage();
  await deviceB.goto('/');
  await expect(deviceB.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  // The sign-in screen has the station default (light) until someone signs in.
  expect(await theme(deviceB)).toBe('light');
  await deviceB.getByLabel(/^User name/).fill('owner');
  await deviceB.getByLabel(/^Password/).fill(ADMIN_PASSWORD);
  await deviceB.getByRole('button', { name: 'Sign in' }).click();
  await expect(deviceB.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
  // The choice made on A appears on B after sign-in.
  await expect.poll(() => theme(deviceB)).toBe('dark');

  // ---- two devices change different choices: both are kept ----
  await deviceB.goto('/configuration?section=general');
  await expect(deviceB.getByLabel('Density', { exact: true })).toHaveValue('');
  await expect(deviceB.getByText(/Saved on the station/)).toBeVisible();
  await deviceB.getByLabel('Density', { exact: true }).selectOption('compact');
  await expect(deviceB.getByText(/Saved on the station/)).toBeVisible({ timeout: 15_000 });
  await expect.poll(async () => (await preferencesOf(deviceB)).revision).toBe(2);
  // Device A still holds revision 1: its save is refused as stale, joined with B's density and sent again.
  await page.getByLabel('Menu', { exact: true }).selectOption('mission');
  await expect(page.getByText(/Saving on the station/)).toBeVisible();
  await expect.poll(async () => (await preferencesOf(page)).revision, { timeout: 15_000 }).toBe(3);
  const joined = await preferencesOf(page);
  expect(joined.preferences).toMatchObject({ theme: 'dark', density: 'compact', menuVariant: 'mission' });
  await expect(page.getByText(/Saved on the station/)).toBeVisible();

  // ---- the person who has no choice gets the administrator default ----
  const created = await page.evaluate(async (password) => {
    const response = await fetch('/api/v1/users', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ userName: 'bia', role: 'operator', password, mustChangePassword: false }),
    });
    return response.status;
  }, BIA_PASSWORD);
  expect(created).toBe(201);
  // The administrator default is edited in Configuration → Interface (generated fields, applied at once).
  await page.goto('/configuration?section=interface');
  for (const label of ['Dashboard style (station default)', 'Theme (station default)', 'Menu variant (station default)']) {
    await expect(page.getByLabel(label, { exact: true })).toBeVisible();
  }
  await page.getByLabel('Theme (station default)', { exact: true }).selectOption('dark');
  await page.getByLabel('Menu variant (station default)', { exact: true }).selectOption('classic');
  await page.getByRole('button', { name: /^Save/ }).first().click();
  await expect(page.getByText(/saved/i).first()).toBeVisible();

  const biaContext = await browser.newContext();
  await startAdvanced(biaContext);
  const bia = await biaContext.newPage();
  // Signed out, the sign-in screen has the station default theme.
  await bia.goto('/');
  await expect(bia.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await expect.poll(() => theme(bia)).toBe('dark');
  const biaSignedOut = await preferencesOf(bia);
  expect(biaSignedOut.revision).toBeNull();
  expect(biaSignedOut.defaults).toMatchObject({ theme: 'dark', menuVariant: 'classic' });
  await signIn(bia, 'bia', BIA_PASSWORD);
  const biaDocument = await preferencesOf(bia);
  // Bia reads nothing of the owner's document, and the defaults apply to Bia.
  expect(biaDocument.revision).toBe(0);
  expect(biaDocument.preferences).toBeNull();
  await bia.goto('/configuration?section=general');
  await expect(bia.getByLabel('Theme', { exact: true })).toHaveValue('');
  await expect(bia.getByRole('option', { name: 'Use the station default (Dark)' })).toBeAttached();
  await expect(bia.getByRole('option', { name: 'Use the station default (Classic)' })).toBeAttached();
  expect(await theme(bia)).toBe('dark');

  // A write must name its revision, and one that is not valid is refused.
  const refused = await bia.evaluate(async () => {
    const missing = await fetch('/api/v1/preferences/ui', {
      method: 'PUT',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ schemaVersion: 1 }),
    });
    const invalid = await fetch('/api/v1/preferences/ui', {
      method: 'PUT',
      headers: { 'content-type': 'application/json', 'if-match': '"0"' },
      body: JSON.stringify({ schemaVersion: 1, theme: 'sepia' }),
    });
    return [missing.status, invalid.status];
  });
  expect(refused).toEqual([428, 400]);

  // 'Follow this device' follows the colour scheme of the device.
  await bia.emulateMedia({ colorScheme: 'light' });
  await bia.getByLabel('Theme', { exact: true }).selectOption('system');
  await expect.poll(() => theme(bia)).toBe('light');
  await bia.emulateMedia({ colorScheme: 'dark' });
  await expect.poll(() => theme(bia)).toBe('dark');
  await expect(bia.getByText(/Saved on the station/)).toBeVisible({ timeout: 15_000 });
  await bia.emulateMedia({ colorScheme: 'light' });
  await bia.reload({ waitUntil: 'domcontentloaded' });
  expect(await theme(bia)).toBe('light');

  await biaContext.close();
  await other.close();
});

test('the choices fit and work on a computer, a tablet and a phone', async ({ page }) => {
  test.setTimeout(120_000);
  // The administrator exists already (the spec shares its server with the test above); sign in.
  await signIn(page, 'owner', ADMIN_PASSWORD);
  const viewports = [
    { name: 'computer', width: 1440, height: 900 },
    { name: 'tablet', width: 820, height: 1180 },
    { name: 'phone', width: 390, height: 844 },
  ];
  for (const viewport of viewports) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height });
    for (const section of ['general', 'interface']) {
      await page.goto(`/configuration?section=${section}`);
      await expect(page.getByRole('heading', { level: 2, name: section === 'general' ? 'General' : 'Interface' })).toBeVisible();
      if (section === 'general') {
        for (const label of ['Dashboard style', 'Theme', 'Density', 'Menu']) {
          const select = page.getByLabel(label, { exact: true });
          await expect(select, `${viewport.name}: ${label}`).toBeVisible();
          const box = await select.boundingBox();
          expect(box, `${viewport.name}: ${label}`).not.toBeNull();
          expect((box?.x ?? 0) + (box?.width ?? 0), `${viewport.name}: ${label} fits`).toBeLessThanOrEqual(viewport.width);
          expect(box?.height ?? 0, `${viewport.name}: ${label} is a touch target`).toBeGreaterThanOrEqual(28);
        }
      }
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.screen.width);
      expect(overflow, `${viewport.name}: ${section} has no horizontal scroll`).toBeLessThanOrEqual(0);
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations.map((violation) => `${viewport.name} ${section}: ${violation.id}`)).toEqual([]);
    }
  }
});
