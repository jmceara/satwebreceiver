// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Browser, BrowserContext, Page } from '@playwright/test';

import { expect, startAdvanced, test } from './fixtures';

/**
 * The widget engine and its edit mode (task 408, ADR-044) against the real binary: the dashboard is drawn on the
 * grid of each device class; the layout is edited with the keyboard, the mouse and touch; it is saved for the person,
 * survives a reload and follows them to another device; and no size scrolls sideways or breaks the accessibility rules.
 */

// The administrator turns authentication on for the whole server: a tag gives this spec a server of its own.
test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'dashboard-widgets', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const PASSWORD = 'owner long password 1';

interface Answer {
  readonly revision: number | null;
  readonly preferences: { dashboards?: Record<string, { pages: Record<string, { grids: { pc?: Place[] | null; tablet?: Place[] | null; phone?: Place[] | null } }> }> } | null;
}
interface Place {
  readonly id: string;
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}

async function stored(page: Page): Promise<Answer> {
  return page.evaluate(async () => {
    const response = await fetch('/api/v1/preferences/ui');
    return (await response.json()) as Answer;
  });
}

async function signIn(page: Page) {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(PASSWORD);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
}

/**
 * These tests exercise the engine on the four blocks of the dashboard of before (`metric-table` and `computer-health`): the default
 * dashboard is style D (task 410), so a person who has no stored layout is given the blocks once, as the edit mode would save them.
 */
async function seedBlocks(page: Page) {
  const seeded = await page.evaluate(async () => {
    const current = (await (await fetch('/api/v1/preferences/ui')).json()) as { revision: number | null; preferences: { dashboards?: Record<string, unknown> } | null };
    if (current.preferences?.dashboards?.['widgets-story'] !== undefined) return false;
    const widgets = [
      { id: 'general', type: 'metric-table', version: 1, options: { group: 'general' } },
      { id: 'health', type: 'computer-health', version: 1, options: {} },
      { id: 'receiver', type: 'metric-table', version: 1, options: { group: 'receiver' } },
      { id: 'processing', type: 'metric-table', version: 1, options: { group: 'processing' } },
    ];
    const pc = [
      { id: 'general', x: 0, y: 0, w: 6, h: 7 },
      { id: 'health', x: 6, y: 0, w: 6, h: 7 },
      { id: 'receiver', x: 0, y: 7, w: 6, h: 6 },
      { id: 'processing', x: 6, y: 7, w: 6, h: 6 },
    ];
    const response = await fetch('/api/v1/preferences/ui', {
      method: 'PUT',
      headers: { 'content-type': 'application/json', 'if-match': `"${String(current.revision ?? 0)}"` },
      body: JSON.stringify({ schemaVersion: 1, dashboards: { 'widgets-story': { pages: { main: { widgets, grids: { pc, tablet: null, phone: null } } } } } }),
    });
    return response.ok;
  });
  if (seeded) await page.reload();
}

interface Device {
  readonly context: BrowserContext;
  readonly page: Page;
}

async function device(browser: Browser, width: number, height: number, touch: boolean): Promise<Device> {
  const context = await browser.newContext({ viewport: { width, height }, hasTouch: touch, isMobile: touch && width < 768 });
  await startAdvanced(context);
  const page = await context.newPage();
  await signIn(page);
  await seedBlocks(page);
  await expect(page.locator('.widget-grid')).toBeVisible();
  return { context, page };
}

const widget = (page: Page, id: string) => page.locator(`[data-widget-id="${id}"]`);

async function box(page: Page, id: string) {
  const found = await widget(page, id).boundingBox();
  if (found === null) throw new Error(`widget ${id} has no box`);
  return found;
}

/** The columns and rows a widget takes on the grid: the height in pixels follows its content, so a wider box may be drawn lower. */
async function cells(page: Page, id: string) {
  return widget(page, id).evaluate((element) => {
    const { gridColumnEnd, gridRowEnd } = getComputedStyle(element);
    return { columns: Number(gridColumnEnd.replace('span ', '')), rows: Number(gridRowEnd.replace('span ', '')) };
  });
}

async function noSidewaysScroll(page: Page) {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
}

async function accessible(page: Page, name: string) {
  // A colour that is still changing (120 ms after a change of theme) is measured half way: the changes that end are let end first.
  await page.evaluate(() => Promise.allSettled(document.getAnimations().filter((one) => one.effect?.getComputedTiming().iterations !== Infinity).map((one) => one.finished)));
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.flatMap((violation) => violation.nodes.map((node) => `${violation.id}: ${node.target.join(' ')}: ${node.failureSummary ?? violation.help}`)), name).toEqual([]);
}

async function touchDrag(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  const session = await page.context().newCDPSession(page);
  await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [from] });
  const steps = 8;
  for (let step = 1; step <= steps; step += 1) {
    await session.send('Input.dispatchTouchEvent', {
      type: 'touchMove',
      touchPoints: [{ x: from.x + ((to.x - from.x) * step) / steps, y: from.y + ((to.y - from.y) * step) / steps }],
    });
  }
  await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await session.detach();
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

test('a computer: drawn on twelve columns, edited with the keyboard, the mouse and the buttons, saved for the person', async ({ browser }) => {
  test.setTimeout(120_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await expect(page.locator('.widgets')).toHaveAttribute('data-device', 'pc');
  await expect(page.locator('.widget-grid')).toHaveCSS('grid-template-columns', /^(\d+(\.\d+)?px ?){12}$/);
  await expect(widget(page, 'general')).toContainText('Software version');
  // Real data or a standard state: no widget of the default layout is a placeholder.
  await expect(page.getByText('Not Implemented')).toHaveCount(0);
  await noSidewaysScroll(page);
  await accessible(page, 'reading');

  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await expect(page.getByText('Editing the dashboard for a computer')).toBeVisible();
  await accessible(page, 'edit mode');

  // Keyboard: arrows move by one cell, the move is announced, Enter confirms.
  const before = await box(page, 'general');
  const handle = page.locator('[data-handle="general"]');
  await handle.focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('.widgets-live')).toContainText(/General information: column \d+, row 1\./);
  await page.keyboard.press('Enter');
  const afterKeyboard = await box(page, 'general');
  expect(afterKeyboard.x).toBeGreaterThanOrEqual(before.x);

  // Mouse: drag the handle of the first widget to the right half, below the others.
  const health = await box(page, 'health');
  const grip = await handle.boundingBox();
  if (grip === null) throw new Error('no handle');
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  await page.mouse.move(health.x + 40, health.y + 40, { steps: 12 });
  await page.mouse.up();
  const afterMouse = await box(page, 'general');
  expect(Math.abs(afterMouse.x - health.x)).toBeLessThan(120);

  // Resize with the corner and with the keys.
  const corner = page.locator('[data-resize="receiver"]');
  await corner.scrollIntoViewIfNeeded();
  const cornerBox = await corner.boundingBox();
  if (cornerBox === null) throw new Error('no corner');
  const receiverBefore = await box(page, 'receiver');
  await page.mouse.move(cornerBox.x + cornerBox.width / 2, cornerBox.y + cornerBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(cornerBox.x - 300, cornerBox.y + 60, { steps: 10 });
  await page.mouse.up();
  const receiverAfter = await box(page, 'receiver');
  expect(receiverAfter.width).toBeLessThan(receiverBefore.width);
  await corner.focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  expect((await box(page, 'receiver')).height).toBeGreaterThan(receiverAfter.height);

  // Hide, undo; the picker lists the catalogue with the state of each type.
  await widget(page, 'processing').getByRole('button', { name: /^Hide / }).click();
  await expect(widget(page, 'processing')).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(widget(page, 'processing')).toHaveCount(1);
  await page.getByRole('button', { name: 'Add widget' }).click();
  // The charts are real widgets now (task 409); the Signal tab still lists types of later tasks as Not Implemented.
  await page.getByRole('tab', { name: 'Signal' }).click();
  await expect(page.getByRole('dialog').getByText('Not Implemented').first()).toBeVisible();
  await accessible(page, 'picker');
  await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();

  // Done saves for the person; a reload and another device show the same layout.
  const layoutBefore = await box(page, 'general');
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.getByText('Saved', { exact: true })).toBeVisible({ timeout: 15_000 });
  const answer = await stored(page);
  expect(answer.revision).toBeGreaterThanOrEqual(1);
  const grid = answer.preferences?.dashboards?.['widgets-story']?.pages['main']?.grids.pc ?? [];
  expect(grid.map((place) => place.id).sort()).toEqual(['general', 'health', 'processing', 'receiver']);
  await page.reload();
  await expect(widget(page, 'general')).toBeVisible();
  expect(Math.abs((await box(page, 'general')).x - layoutBefore.x)).toBeLessThan(2);
  const other = await device(browser, 1440, 900, false);
  expect(Math.abs((await box(other.page, 'general')).x - layoutBefore.x)).toBeLessThan(2);
  await other.context.close();

  // Reset returns to the default of the style.
  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await page.getByRole('button', { name: 'Reset layout' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Reset' }).click();
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.getByText('Saved', { exact: true })).toBeVisible({ timeout: 15_000 });
  await page.evaluate(() => { document.documentElement.dataset['theme'] = 'dark'; });
  await accessible(page, 'dark');
  await context.close();
});

test('a tablet: six columns, touch drag and resize', async ({ browser }) => {
  test.setTimeout(90_000);
  const { context, page } = await device(browser, 820, 1180, true);
  await expect(page.locator('.widgets')).toHaveAttribute('data-device', 'tablet');
  await expect(page.locator('.widget-grid')).toHaveCSS('grid-template-columns', /^(\d+(\.\d+)?px ?){6}$/);
  await noSidewaysScroll(page);
  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await expect(page.getByText('Editing the dashboard for a tablet')).toBeVisible();
  // A touch target is at least 44 px.
  const grip = await page.locator('[data-handle="general"]').boundingBox();
  expect(grip?.width).toBeGreaterThanOrEqual(44);
  await accessible(page, 'tablet edit mode');

  const corner = await page.locator('[data-resize="general"]').boundingBox();
  const sizeBefore = await cells(page, 'general');
  if (corner === null) throw new Error('no corner');
  await touchDrag(page, { x: corner.x + corner.width / 2, y: corner.y + corner.height / 2 }, { x: corner.x + corner.width / 2 + 140, y: corner.y + corner.height / 2 + 70 });
  const sizeAfter = await cells(page, 'general');
  expect(sizeAfter.columns).toBeGreaterThan(sizeBefore.columns);
  expect(sizeAfter.rows).toBeGreaterThan(sizeBefore.rows);

  const handle = await page.locator('[data-handle="health"]').boundingBox();
  const healthBefore = await box(page, 'health');
  if (handle === null) throw new Error('no handle');
  await touchDrag(page, { x: handle.x + handle.width / 2, y: handle.y + handle.height / 2 }, { x: handle.x + handle.width / 2 - 300, y: handle.y + handle.height / 2 + 300 });
  const healthAfter = await box(page, 'health');
  expect(healthAfter.x !== healthBefore.x || healthAfter.y !== healthBefore.y).toBe(true);
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.getByText('Saved', { exact: true })).toBeVisible({ timeout: 15_000 });
  const answer = await stored(page);
  expect(answer.preferences?.dashboards?.['widgets-story']?.pages['main']?.grids.tablet).toBeTruthy();
  await noSidewaysScroll(page);
  await context.close();
});

test('a phone: one column, the order and the height can change, the page never scrolls sideways', async ({ browser }) => {
  test.setTimeout(90_000);
  const { context, page } = await device(browser, 390, 844, true);
  await expect(page.locator('.widgets')).toHaveAttribute('data-device', 'phone');
  // Two columns for reading, so small cards pair; a widget that is not small takes both. Editing goes back to one column.
  await expect(page.locator('.widget-grid')).toHaveCSS('grid-template-columns', /^(\d+(\.\d+)?px ?){2}$/);
  await noSidewaysScroll(page);
  await accessible(page, 'phone reading');

  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await expect(page.getByText(/On a phone the width is fixed/)).toBeVisible();
  await expect(page.locator('.widget-grid')).toHaveCSS('grid-template-columns', /^\d+(\.\d+)?px$/);
  await noSidewaysScroll(page);
  await accessible(page, 'phone edit mode');
  const order = async () => page.evaluate(() => [...document.querySelectorAll('[data-widget-id]')].sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top).map((element) => element.getAttribute('data-widget-id')));
  const first = (await order())[0];
  await widget(page, first ?? '').getByRole('button', { name: /^Move .* later$/ }).click();
  expect((await order())[1]).toBe(first);
  const target = (await order())[0] ?? '';
  const rowsBefore = (await cells(page, target)).rows;
  await page.locator(`[data-resize="${target}"]`).focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  expect((await cells(page, target)).rows).toBeGreaterThan(rowsBefore);
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.getByText('Saved', { exact: true })).toBeVisible({ timeout: 15_000 });
  const answer = await stored(page);
  expect(answer.preferences?.dashboards?.['widgets-story']?.pages['main']?.grids.phone).toBeTruthy();
  await noSidewaysScroll(page);
  await context.close();
});

test('the Portuguese interface has the edit mode translated', async ({ browser }) => {
  const { context, page } = await device(browser, 1440, 900, false);
  await page.evaluate(() => { window.localStorage.setItem('swr.language', 'pt-BR'); });
  await page.reload();
  await expect(page.getByRole('button', { name: 'Editar dashboard' })).toBeVisible();
  await page.getByRole('button', { name: 'Editar dashboard' }).click();
  await expect(page.getByRole('button', { name: 'Adicionar widget' })).toBeVisible();
  await expect(page.getByText('Editando a dashboard para um computador')).toBeVisible();
  await page.getByRole('button', { name: 'Cancelar' }).click();
  await context.close();
});
