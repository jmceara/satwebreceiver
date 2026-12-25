// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Browser, BrowserContext, Page } from '@playwright/test';

import { expect, startAdvanced, test } from './fixtures';

/**
 * Dashboard style A, Mission control (task 412), against the real binary: the page at the three sizes in both themes beside the rows of
 * its approved mockup, the zoom one bar gives to every chart, the density, and an edit the station keeps. A fresh station has no image,
 * no pipeline and no history, so the widgets show their real empty states; nothing is seeded.
 */

test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'dashboard-mission', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const PASSWORD = 'owner long password 1';

type Row = { readonly height: number; readonly cells: readonly (readonly [id: string, width: number])[] };

/**
 * The rows of the approved mockup (docs/frontend/mockups/dashboard-mockup-a.html) under its bar at the three sizes: which widgets stand
 * side by side, the share of the width each takes and the height of the row, in px.
 */
const MOCKUP: Readonly<Record<'pc' | 'tablet' | 'phone', { readonly gap: number; readonly rows: readonly Row[] }>> = {
  pc: {
    gap: 12,
    rows: [
      { height: 163, cells: [['steps', 1]] },
      { height: 340, cells: [['chart-signal', 8 / 12], ['events', 4 / 12]] },
      { height: 334, cells: [['chart-packets', 1 / 2], ['chart-images', 1 / 2]] },
      { height: 334, cells: [['chart-host', 1 / 2], ['chart-frames', 1 / 2]] },
      { height: 118, cells: [['metrics', 1]] },
    ],
  },
  tablet: {
    gap: 12,
    rows: [
      { height: 267, cells: [['steps', 1]] },
      { height: 342, cells: [['chart-signal', 1]] },
      { height: 340, cells: [['events', 1]] },
      { height: 380, cells: [['chart-packets', 1 / 2], ['chart-images', 1 / 2]] },
      { height: 432, cells: [['chart-host', 1 / 2], ['chart-frames', 1 / 2]] },
      { height: 126, cells: [['metrics', 1]] },
    ],
  },
  phone: {
    gap: 12,
    rows: [
      { height: 457, cells: [['steps', 1]] },
      { height: 386, cells: [['chart-signal', 1]] },
      { height: 340, cells: [['events', 1]] },
      { height: 352, cells: [['chart-packets', 1]] },
      { height: 342, cells: [['chart-images', 1]] },
      { height: 376, cells: [['chart-host', 1]] },
      { height: 422, cells: [['chart-frames', 1]] },
      { height: 180, cells: [['metrics', 1]] },
    ],
  },
};

/** Fails when the page leaves the rows and the proportions of the mockup; a fresh station has no figures, so a box may be shorter. */
async function likeTheMockup(page: Page, deviceClass: 'pc' | 'tablet' | 'phone') {
  const { gap, rows } = MOCKUP[deviceClass];
  const measured = await page.evaluate(() => {
    const rect = (element: Element | null) => {
      if (element === null) throw new Error('missing');
      const { left, top, width, height } = element.getBoundingClientRect();
      return { x: left, y: top + window.scrollY, width, height };
    };
    return {
      grid: rect(document.querySelector('.widget-grid:not(.widget-top)')),
      top: rect(document.querySelector('.widget-top')),
      bar: rect(document.querySelector('.mission-bar')),
      overview: rect(document.querySelector('.mission-overview')),
      boxes: Object.fromEntries([...document.querySelectorAll<HTMLElement>('[data-widget-id]')].map((element) => [element.dataset['widgetId'] ?? '', rect(element)])),
    };
  });
  expect(measured.top.y + measured.top.height, 'the status and the key figures stand above the bar').toBeLessThanOrEqual(measured.bar.y + 1);
  expect(measured.bar.y + measured.bar.height, 'the bar stands above the overview').toBeLessThanOrEqual(measured.overview.y + 1);
  expect(Math.abs(measured.overview.height - 78), 'height of the overview').toBeLessThanOrEqual(4);
  expect(measured.overview.y + measured.overview.height, 'the overview stands above the widgets').toBeLessThanOrEqual(measured.grid.y);
  let bottom: number | null = null;
  for (const { height, cells } of rows) {
    let x = measured.grid.x;
    const name = cells.map(([id]) => id).join(' + ');
    const top = measured.boxes[cells[0]?.[0] ?? '']?.y ?? Number.NaN;
    if (bottom !== null) expect(Math.abs(top - bottom - gap), `${name}: gap above`).toBeLessThanOrEqual(6);
    for (const [id, share] of cells) {
      const box = measured.boxes[id];
      if (box === undefined) throw new Error(`no ${id}`);
      const width = (measured.grid.width + gap) * share - gap;
      expect(Math.abs(box.x - x), `${id}: left edge`).toBeLessThanOrEqual(4);
      expect(Math.abs(box.width - width), `${id}: width`).toBeLessThanOrEqual(4);
      expect(Math.abs(box.y - top), `${id}: in the row of ${name}`).toBeLessThanOrEqual(2);
      expect(box.height, `${id}: height`).toBeLessThanOrEqual(height * 1.3 + 12);
      x += width + gap;
      bottom = Math.max(bottom ?? 0, box.y + box.height);
    }
  }
}

async function signIn(page: Page) {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(PASSWORD);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
}

async function device(browser: Browser, width: number, height: number, touch: boolean): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext({ viewport: { width, height }, hasTouch: touch, isMobile: touch && width < 768 });
  await startAdvanced(context);
  const page = await context.newPage();
  await signIn(page);
  return { context, page };
}

async function settled(page: Page) {
  await expect(page.locator('.widget-grid').last()).toBeVisible();
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 20_000 });
  await expect(page.getByText('Loading')).toHaveCount(0, { timeout: 20_000 });
}

/** Chooses the style on the dashboard, where a computer and a tablet have the choice. */
async function chooseStyle(page: Page, label: string) {
  const chooser = page.getByRole('combobox', { name: 'Dashboard style' });
  await chooser.selectOption({ label });
  const id = await chooser.inputValue();
  // The choice reaches the station a couple of seconds later.
  await expect
    .poll(async () => page.evaluate(async () => JSON.stringify(await (await fetch('/api/v1/preferences/ui')).json())), { timeout: 15_000 })
    .toContain(`"dashboardStyle":"${id}"`);
}

async function noSidewaysScroll(page: Page) {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
}

async function bothThemes(page: Page, name: string) {
  for (const theme of ['light', 'dark']) {
    await page.evaluate((value) => {
      document.documentElement.dataset['theme'] = value;
    }, theme);
    await page.waitForTimeout(700);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations.map((violation) => `${violation.id}: ${violation.help} (${violation.nodes.map((node) => node.target.join(' ')).slice(0, 3).join(' | ')})`), `${name} (${theme})`).toEqual([]);
  }
}

test('creates the administrator', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Create the administrator' }).click();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(PASSWORD);
  await page.getByLabel(/^Repeat the password/).fill(PASSWORD);
  await page.getByRole('button', { name: 'Create the administrator' }).click();
  await expect(page.locator('.menu-user')).toContainText('owner');
});

test('style A is chosen on the dashboard', async ({ browser }) => {
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  await chooseStyle(page, 'Mission control');
  await expect(page.locator('.mission-overview')).toBeVisible();
  await context.close();
});

for (const [name, width, height, touch, deviceClass] of [
  ['a computer', 1440, 900, false, 'pc'],
  ['a tablet', 820, 1180, true, 'tablet'],
  ['a phone', 390, 844, true, 'phone'],
] as const) {
  test(`${name}: style A stands as its mockup, with real data or standard states, in both themes, without sideways scroll`, async ({ browser }, testInfo) => {
    test.setTimeout(180_000);
    const { context, page } = await device(browser, width, height, touch);
    await settled(page);
    await expect(page.locator('.widgets')).toHaveAttribute('data-device', deviceClass);
    await expect(page.locator('.widgets')).toHaveAttribute('data-density', 'compact');
    await expect(page.getByText('Not Implemented')).toHaveCount(0);
    await expect(page.getByText('This widget stopped working')).toHaveCount(0);
    await expect(page.locator('.status-strip').getByText('No pipeline')).toBeVisible();
    await noSidewaysScroll(page);
    await likeTheMockup(page, deviceClass);
    await page.screenshot({ path: testInfo.outputPath(`mission-${deviceClass}.png`), fullPage: true });
    await bothThemes(page, name);
    await context.close();
  });
}

test('the zoom of the bar answers the keyboard and is for every chart, and a new range forgets it', async ({ browser }) => {
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  await page.getByRole('button', { name: 'Zoom in' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button', { name: 'Reset zoom' })).toBeVisible();
  await expect(page.locator('.overview-window')).not.toHaveAttribute('data-full');
  await page.getByRole('group', { name: 'Time range of the dashboard' }).getByRole('button', { name: '24 h' }).click();
  await expect(page.getByRole('button', { name: 'Reset zoom' })).toHaveCount(0);
  await context.close();
});

test('the station keeps an edit of style A, and the other styles keep their own layout', async ({ browser }) => {
  test.setTimeout(150_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const before = await page.locator('[data-widget-id]').count();
  // The first edit sends the whole layout to the station, which refuses a place out of its limits.
  const saved = page.waitForResponse((response) => response.url().endsWith('/api/v1/preferences/ui') && response.request().method() === 'PUT' && (response.request().postData() ?? '').includes('"mission-control":'));
  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await page.locator('[data-widget-id="chart-frames"]').getByRole('button', { name: /Remove/ }).click();
  await page.getByRole('button', { name: 'Done' }).click();
  expect((await saved).status()).toBe(200);
  await expect(page.locator('[data-widget-id]')).toHaveCount(before - 1);
  await chooseStyle(page, 'Widgets and story');
  await settled(page);
  await expect(page.locator('[data-widget-id="story"]')).toBeVisible();
  await chooseStyle(page, 'Mission control');
  await page.reload();
  await settled(page);
  await expect(page.locator('[data-widget-id]')).toHaveCount(before - 1);
  await expect(page.locator('[data-widget-id="chart-frames"]')).toHaveCount(0);
  await context.close();
});
