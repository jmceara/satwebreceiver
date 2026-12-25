// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Browser, BrowserContext, Page } from '@playwright/test';

import { expect, startAdvanced, test } from './fixtures';

/**
 * Dashboard style C, Signal chain (task 414), against the real binary: the page at the three sizes in both themes beside the rows of its
 * approved mockup, the choice of the measurement of the history, the zoom by keyboard, and an edit the station keeps. A fresh station has
 * no pipeline and no image, so the widgets show their real empty states; nothing is seeded.
 */

test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'dashboard-chain', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const PASSWORD = 'owner long password 1';

type Row = { readonly height: number; readonly cells: readonly (readonly [id: string, width: number])[] };

/**
 * The rows of the approved mockup (docs/frontend/mockups/dashboard-mockup-c-signal-chain.html) under its title at the three sizes: which widgets stand
 * side by side, the share of the width each takes and the height of the row, in px.
 */
const MOCKUP: Readonly<Record<'pc' | 'tablet' | 'phone', { readonly gap: number; readonly rows: readonly Row[] }>> = {
  pc: {
    gap: 16,
    rows: [
      { height: 736, cells: [['chain', 1]] },
      { height: 137, cells: [['figures', 1]] },
      { height: 447, cells: [['spectrum', 8 / 12], ['constellation', 4 / 12]] },
      { height: 497, cells: [['history', 8 / 12], ['gauges', 4 / 12]] },
      { height: 499, cells: [['losses', 1 / 2], ['health', 1 / 2]] },
      { height: 388, cells: [['images', 1]] },
      { height: 74, cells: [['metrics', 1]] },
    ],
  },
  tablet: {
    gap: 16,
    rows: [
      { height: 1263, cells: [['chain', 1]] },
      { height: 285, cells: [['figures', 1]] },
      { height: 457, cells: [['spectrum', 1]] },
      { height: 435, cells: [['constellation', 1 / 2], ['gauges', 1 / 2]] },
      { height: 517, cells: [['history', 1]] },
      { height: 740, cells: [['losses', 1 / 2], ['health', 1 / 2]] },
      { height: 411, cells: [['images', 1]] },
      { height: 74, cells: [['metrics', 1]] },
    ],
  },
  phone: {
    gap: 16,
    rows: [
      { height: 1605, cells: [['chain', 1]] },
      { height: 422, cells: [['figures', 1]] },
      { height: 502, cells: [['spectrum', 1]] },
      { height: 391, cells: [['constellation', 1]] },
      { height: 610, cells: [['history', 1]] },
      { height: 431, cells: [['gauges', 1]] },
      { height: 617, cells: [['losses', 1]] },
      { height: 526, cells: [['health', 1]] },
      { height: 534, cells: [['images', 1]] },
      { height: 74, cells: [['metrics', 1]] },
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
      grid: rect(document.querySelector('.widget-grid')),
      bar: rect(document.querySelector('.chain-bar')),
      boxes: Object.fromEntries([...document.querySelectorAll<HTMLElement>('[data-widget-id]')].map((element) => [element.dataset['widgetId'] ?? '', rect(element)])),
    };
  });
  expect(measured.bar.y + measured.bar.height, 'the title stands above the widgets').toBeLessThanOrEqual(measured.grid.y);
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

test('style C is chosen on the dashboard', async ({ browser }) => {
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  await chooseStyle(page, 'Signal chain');
  await expect(page.locator('.chain-bar')).toBeVisible();
  await context.close();
});

for (const [name, width, height, touch, deviceClass] of [
  ['a computer', 1440, 900, false, 'pc'],
  ['a tablet', 820, 1180, true, 'tablet'],
  ['a phone', 390, 844, true, 'phone'],
] as const) {
  test(`${name}: style C stands as its mockup, with real data or standard states, in both themes, without sideways scroll`, async ({ browser }, testInfo) => {
    test.setTimeout(180_000);
    const { context, page } = await device(browser, width, height, touch);
    await settled(page);
    await expect(page.locator('.widgets')).toHaveAttribute('data-device', deviceClass);
    await expect(page.locator('.widgets')).toHaveAttribute('data-density', 'comfortable');
    await expect(page.getByText('Not Implemented')).toHaveCount(0);
    await expect(page.getByText('This widget stopped working')).toHaveCount(0);
    await expect(page.getByText('No pipeline is set up.')).toBeVisible();
    await expect(page.locator('[data-widget-id="chain"]').getByText('No reception to show')).toBeVisible();
    await noSidewaysScroll(page);
    await likeTheMockup(page, deviceClass);
    await page.screenshot({ path: testInfo.outputPath(`chain-${deviceClass}.png`), fullPage: true });
    await bothThemes(page, name);
    await context.close();
  });
}

test('the history shows the measurement a key figure asks for, and keeps the one chosen in it', async ({ browser }) => {
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const choice = page.getByRole('combobox', { name: 'Measurement shown' });
  await page.locator('[data-widget-id="figures"]').getByRole('button', { name: /CPU/ }).click();
  await expect(choice).toHaveValue('host');
  await expect(choice).toBeInViewport();
  const saved = page.waitForResponse((response) => response.url().endsWith('/api/v1/preferences/ui') && response.request().method() === 'PUT' && (response.request().postData() ?? '').includes('"chart":"temperature"'));
  await choice.selectOption('temperature');
  expect((await saved).status()).toBe(200);
  await page.reload();
  await settled(page);
  await expect(choice).toHaveValue('temperature');
  await context.close();
});

test('the station keeps an edit of style C, and the other styles keep their own layout', async ({ browser }) => {
  test.setTimeout(150_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const before = await page.locator('[data-widget-id]').count();
  // The first edit sends the whole layout to the station, which refuses a place out of its limits.
  const saved = page.waitForResponse((response) => response.url().endsWith('/api/v1/preferences/ui') && response.request().method() === 'PUT' && (response.request().postData() ?? '').includes('"signal-chain":'));
  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await page.locator('[data-widget-id="gauges"]').getByRole('button', { name: /Remove/ }).click();
  await page.getByRole('button', { name: 'Done' }).click();
  expect((await saved).status()).toBe(200);
  await expect(page.locator('[data-widget-id]')).toHaveCount(before - 1);
  await chooseStyle(page, 'Widgets and story');
  await settled(page);
  await expect(page.locator('[data-widget-id="story"]')).toBeVisible();
  await chooseStyle(page, 'Signal chain');
  await page.reload();
  await settled(page);
  await expect(page.locator('[data-widget-id]')).toHaveCount(before - 1);
  await expect(page.locator('[data-widget-id="gauges"]')).toHaveCount(0);
  await context.close();
});
