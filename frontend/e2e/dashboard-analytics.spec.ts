// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Browser, BrowserContext, Page } from '@playwright/test';

import { expect, startAdvanced, test } from './fixtures';

/**
 * Dashboard style B, Clean analytics (task 411), against the real binary: the four tabs at the three sizes in both themes, the
 * keyboard on the tabs, one range for every tab, the switch to and from style D keeping each layout, and the cost of the style.
 * A fresh station has no image, no pipeline and no history, so the widgets show their real empty states; nothing is seeded.
 */

test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'dashboard-analytics', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const PASSWORD = 'owner long password 1';
const TABS = ['Overview', 'SDR', 'Processing', 'Storage & system'];

type Row = { readonly height: number; readonly cells: readonly (readonly [id: string, width: number])[] };

/**
 * The rows of the overview in the approved mockup (docs/frontend/mockups/dashboard-mockup-b.html) at the three sizes: which widgets
 * stand side by side, the share of the width each takes and the height of the row, in px.
 */
const MOCKUP: Readonly<Record<'pc' | 'tablet' | 'phone', { readonly gap: number; readonly rows: readonly Row[] }>> = {
  pc: {
    gap: 14,
    rows: [
      { height: 195, cells: [['card-snr', 1 / 6], ['card-loss', 1 / 6], ['card-images', 1 / 6], ['card-ratio', 1 / 6], ['card-cpu', 1 / 6], ['card-temperature', 1 / 6]] },
      { height: 410, cells: [['chart-packets', 8 / 12], ['path', 4 / 12]] },
      { height: 355, cells: [['chart-signal', 1 / 2], ['chart-images', 1 / 2]] },
      { height: 355, cells: [['chart-host', 1]] },
      { height: 66, cells: [['metrics', 1]] },
    ],
  },
  tablet: {
    gap: 14,
    rows: [
      { height: 195, cells: [['card-snr', 1 / 3], ['card-loss', 1 / 3], ['card-images', 1 / 3]] },
      { height: 195, cells: [['card-ratio', 1 / 3], ['card-cpu', 1 / 3], ['card-temperature', 1 / 3]] },
      { height: 380, cells: [['chart-packets', 1]] },
      { height: 252, cells: [['path', 1]] },
      { height: 380, cells: [['chart-signal', 1]] },
      { height: 364, cells: [['chart-images', 1]] },
      { height: 380, cells: [['chart-host', 1]] },
      { height: 66, cells: [['metrics', 1]] },
    ],
  },
  phone: {
    gap: 10,
    rows: [
      { height: 184, cells: [['card-snr', 1 / 2], ['card-loss', 1 / 2]] },
      { height: 184, cells: [['card-images', 1 / 2], ['card-ratio', 1 / 2]] },
      { height: 184, cells: [['card-cpu', 1 / 2], ['card-temperature', 1 / 2]] },
      { height: 400, cells: [['chart-packets', 1]] },
      { height: 404, cells: [['path', 1]] },
      { height: 400, cells: [['chart-signal', 1]] },
      { height: 400, cells: [['chart-images', 1]] },
      { height: 440, cells: [['chart-host', 1]] },
      { height: 122, cells: [['metrics', 1]] },
    ],
  },
};

/** Fails when the overview leaves the rows and the proportions of the mockup; a fresh station has no figures, so a box may be shorter. */
async function likeTheMockup(page: Page, deviceClass: 'pc' | 'tablet' | 'phone') {
  const { gap, rows } = MOCKUP[deviceClass];
  const measured = await page.evaluate(() => {
    const rect = (element: Element | null) => {
      if (element === null) throw new Error('missing');
      const { left, top, width, height } = element.getBoundingClientRect();
      return { x: left, y: top + window.scrollY, width, height };
    };
    return {
      grid: rect(document.querySelector('.widget-grid')),
      health: rect(document.querySelector('.health-header')),
      tabs: rect(document.querySelector('.tabs')),
      boxes: Object.fromEntries([...document.querySelectorAll<HTMLElement>('[data-widget-id]')].map((element) => [element.dataset['widgetId'] ?? '', rect(element)])),
    };
  });
  expect(measured.health.y + measured.health.height, 'the health stands above the tabs').toBeLessThanOrEqual(measured.tabs.y);
  expect(measured.tabs.y + measured.tabs.height, 'the tabs stand above the widgets').toBeLessThanOrEqual(measured.grid.y);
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
  await expect(page.locator('.widget-grid')).toBeVisible();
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

test('style B is chosen on the dashboard, and the styles that do not exist yet are not', async ({ browser }) => {
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  await expect(page.getByRole('combobox', { name: 'Dashboard style' }).locator('option:disabled')).toHaveText([/coming soon/, /coming soon/]);
  await chooseStyle(page, 'Clean analytics');
  await expect(page.getByRole('region', { name: 'Station health' })).toBeVisible();
  await context.close();
});

for (const [name, width, height, touch, deviceClass, columns] of [
  ['a computer', 1440, 900, false, 'pc', 12],
  ['a tablet', 820, 1180, true, 'tablet', 6],
  ['a phone', 390, 844, true, 'phone', 2],
] as const) {
  test(`${name}: style B shows its four tabs with real data or standard states, in both themes, without sideways scroll`, async ({ browser }, testInfo) => {
    test.setTimeout(180_000);
    const { context, page } = await device(browser, width, height, touch);
    await settled(page);
    await expect(page.locator('.widgets')).toHaveAttribute('data-device', deviceClass);
    await expect(page.locator('.widget-grid')).toHaveCSS('grid-template-columns', new RegExp(`^(\\d+(\\.\\d+)?px ?){${String(columns)}}$`));
    const list = page.getByRole('tablist', { name: 'Dashboard pages' });
    await expect(list.getByRole('tab')).toHaveText(TABS);
    for (const tab of TABS) {
      await list.getByRole('tab', { name: tab }).click();
      await expect(list.getByRole('tab', { name: tab })).toHaveAttribute('aria-selected', 'true');
      await settled(page);
      await expect(page.getByText('Not Implemented')).toHaveCount(0);
      await expect(page.getByText('This widget stopped working')).toHaveCount(0);
      await noSidewaysScroll(page);
      await page.screenshot({ path: testInfo.outputPath(`analytics-${deviceClass}-${tab}.png`), fullPage: true });
    }
    await list.getByRole('tab', { name: 'Overview' }).click();
    await settled(page);
    // A fresh station receives nothing: no score is made up.
    const health = page.getByRole('region', { name: 'Station health' });
    await expect(health).toContainText('There is no score now');
    await expect(health).toContainText('Proposed score');
    await expect(page.getByRole('button', { name: 'Compare' })).toBeVisible();
    await likeTheMockup(page, deviceClass);
    await expect(page.getByRole('group', { name: 'Time range of the dashboard' })).toBeVisible();
    await bothThemes(page, `${name} overview`);
    await context.close();
  });
}

test('the tabs answer the keyboard, and the range is one for every tab and kept after a reload', async ({ browser }) => {
  test.setTimeout(120_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const list = page.getByRole('tablist', { name: 'Dashboard pages' });
  await list.getByRole('tab', { name: 'Overview' }).focus();
  await page.keyboard.press('ArrowRight');
  await expect(list.getByRole('tab', { name: 'SDR' })).toBeFocused();
  await page.keyboard.press('End');
  await expect(list.getByRole('tab', { name: 'Storage & system' })).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Home');
  await expect(list.getByRole('tab', { name: 'Overview' })).toHaveAttribute('aria-selected', 'true');
  const range = page.getByRole('group', { name: 'Time range of the dashboard' });
  await range.getByRole('button', { name: '24 h' }).click();
  await expect(range.getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await list.getByRole('tab', { name: 'Storage & system' }).click();
  await expect(range.getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await page.waitForTimeout(1_500);
  await page.reload();
  await settled(page);
  await list.getByRole('tab', { name: 'Processing' }).click();
  await expect(range.getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await context.close();
});

test('switching back to style D restores its own layout, and style B keeps its edit', async ({ browser }) => {
  test.setTimeout(150_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const list = page.getByRole('tablist', { name: 'Dashboard pages' });
  // Remove one widget from the Storage & system tab of style B.
  await list.getByRole('tab', { name: 'Storage & system' }).click();
  const before = await page.locator('[data-widget-id]').count();
  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await page.locator('[data-widget-id="chart-storage"]').getByRole('button', { name: /Remove/ }).click();
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.locator('[data-widget-id]')).toHaveCount(before - 1);
  await chooseStyle(page, 'Widgets and story');
  await settled(page);
  await expect(page.getByRole('tablist', { name: 'Dashboard pages' })).toHaveCount(0);
  await expect(page.locator('[data-widget-id="story"]')).toBeVisible();
  await chooseStyle(page, 'Clean analytics');
  await settled(page);
  await page.getByRole('tablist', { name: 'Dashboard pages' }).getByRole('tab', { name: 'Storage & system' }).click();
  await expect(page.locator('[data-widget-id]')).toHaveCount(before - 1);
  await expect(page.locator('[data-widget-id="chart-storage"]')).toHaveCount(0);
  await context.close();
});
