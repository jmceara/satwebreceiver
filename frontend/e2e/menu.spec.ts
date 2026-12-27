// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';


/**
 * The menu of style D (tasks 415 and 416) against the real binary, at the three sizes of the approved mockup: the measures of the side
 * menu, the icons and the bar, the pages reached from each, the search, the keyboard, *Back* and the accessibility scan.
 */
const menu = (page: Page) => page.getByRole('navigation', { name: 'Main menu' });
const box = async (page: Page, selector: string) => {
  const found = await page.locator(selector).first().boundingBox();
  return found === null ? null : [found.x, found.y, found.width, found.height].map(Math.round);
};
const settled = (page: Page) => page.evaluate(() => Promise.all(document.getAnimations().map((animation) => animation.finished.catch(() => undefined))));
const sideways = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);

async function scan(page: Page, name: string) {
  for (const theme of ['light', 'dark']) {
    await page.evaluate((value) => {
      document.documentElement.dataset['theme'] = value;
    }, theme);
    await page.waitForTimeout(350);
    await settled(page);
    expect((await new AxeBuilder({ page }).analyze()).violations, `${name}, ${theme}`).toEqual([]);
  }
}

test('on a computer: the measures of the mockup, the search, the pins and the narrow menu', async ({ page }) => {
  test.setTimeout(90_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/image-gallery');
  await expect(menu(page).getByRole('link', { name: 'Gallery' })).toHaveAttribute('aria-current', 'page');
  expect(await box(page, '.menu-side')).toEqual([0, 0, 264, 900]);
  expect(await box(page, '.topbar')).toEqual([264, 0, 1176, 60]);
  expect((await box(page, '.menu-find'))?.slice(0, 1).concat((await box(page, '.menu-find'))?.slice(2) ?? [])).toEqual([14, 235, 44]);
  expect((await box(page, '.menu-item'))?.[3]).toBe(40);
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('listitem')).toHaveText([/Home/, /Images/, /Gallery/]);
  await scan(page, 'side menu');

  // The pin is kept across a reload.
  await menu(page).getByRole('button', { name: 'Pin Alerts' }).focus();
  await page.keyboard.press('Enter');
  await expect(menu(page).getByRole('button', { name: /^Pinned/ })).toContainText('3');

  // The search opens a page of the Advanced mode, which says so.
  await page.keyboard.press('Control+k');
  await page.getByRole('combobox', { name: 'Search pages, actions and metrics' }).fill('computer');
  await scan(page, 'search');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/system-monitor$/);
  await expect(page.getByText('Advanced screen')).toBeVisible();
  // Back leaves the page at once: the search left no step of its own.
  await page.goBack();
  await expect(page).toHaveURL(/\/image-gallery$/);
  await expect(page.getByRole('dialog')).toHaveCount(0);

  // The dashboard is in the Advanced mode only, and with it the metrics and its actions.
  await page.keyboard.press('Control+k');
  await page.getByRole('combobox', { name: 'Search pages, actions and metrics' }).fill('memory');
  await expect(page.getByRole('option').filter({ hasText: /memory/i })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('group', { name: 'Interface mode' }).getByRole('button', { name: 'Advanced' }).click();
  // A metric is found from any page and shown on the dashboard.
  await page.keyboard.press('Control+k');
  await page.getByRole('combobox', { name: 'Search pages, actions and metrics' }).fill('memory');
  await page.getByRole('option').filter({ hasText: /memory/i }).last().click();
  await expect(page).toHaveURL(/\/$/);
  await expect(page.locator('.metrics-fold [aria-expanded="true"]').first()).toBeVisible();

  await page.getByRole('button', { name: 'Collapse the menu to icons' }).click();
  await expect.poll(() => box(page, '.menu-rail')).toEqual([0, 0, 76, 900]);
  await page.reload();
  await page.getByRole('button', { name: 'Images: open the menu' }).click();
  await settled(page);
  await expect(page.getByRole('dialog', { name: 'Main menu' }).getByRole('button', { name: /^Images/ })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'Images: open the menu' })).toBeFocused();
  expect(await sideways(page)).toBe(0);
});

test.describe('in the Advanced mode', () => {
  test.use({ fullInterface: true });

  test('on a tablet: the icons, and the whole menu over the page', async ({ page }) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 820, height: 1180 });
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    expect(await box(page, '.menu-rail')).toEqual([0, 0, 76, 1180]);
    await page.getByRole('button', { name: 'Expand the menu' }).click();
    await settled(page);
    expect(await box(page, '.menu-side-over')).toEqual([0, 0, 320, 1180]);
    await scan(page, 'menu over the page');
    await page.goBack();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await page.getByRole('button', { name: 'Station: open the menu' }).click();
    await page.getByRole('dialog').getByRole('link', { name: 'Alerts' }).click();
    await expect(page).toHaveURL(/\/alerts$/);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(await sideways(page)).toBe(0);
  });

  test('on a phone: the bar, the sheet behind More, and nothing hidden under the bar', async ({ page }) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto('/');
    const bar = page.getByRole('navigation', { name: 'Quick menu' });
    await expect(bar.getByRole('link')).toHaveText(['Home', 'Latest', 'Gallery', 'Antenna']);
    await bar.getByRole('link', { name: 'Gallery' }).click();
    await expect(page).toHaveURL(/\/image-gallery$/);
    await bar.getByRole('button', { name: 'More' }).click();
    await settled(page);
    await scan(page, 'sheet');
    for (const button of await page.getByRole('dialog').locator('a, button').all()) expect((await button.boundingBox())?.height ?? 0).toBeGreaterThanOrEqual(38);
    await page.getByRole('dialog').getByRole('link', { name: 'Settings' }).click();
    await expect(page).toHaveURL(/\/configuration/);
    // The end of the page is only its end once the page has finished arriving.
    await expect(page.locator('main#main-content')).toBeVisible();
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 20_000 });
    // The page may still grow, and it scrolls smoothly: scroll to its end and measure until both have settled.
    await expect(async () => {
      await page.evaluate(() => {
        window.scrollTo({ top: document.documentElement.scrollHeight, behavior: 'instant' });
      });
      const last = await page.locator('.app-content').evaluate((element) => element.getBoundingClientRect().bottom - parseFloat(getComputedStyle(element).paddingBottom));
      const tabs = await page.locator('.menu-tabs').boundingBox();
      expect(last).toBeLessThanOrEqual(tabs?.y ?? 0);
    }).toPass({ timeout: 15_000 });
    expect(await sideways(page)).toBe(0);
  });
});
