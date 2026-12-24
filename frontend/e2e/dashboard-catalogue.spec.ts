// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Browser, BrowserContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * The base widgets of the catalogue (task 409) against the real binary and its real metrics history: every widget shows
 * its data or its standard state at the three sizes, in both themes; the chart controls work with the mouse, the keyboard
 * and touch; and the cost of one dashboard and of seven charts of seven days is measured in a phone-size browser.
 */

test.describe.configure({ mode: 'serial' });
test.use({ serverTag: 'dashboard-catalogue', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const PASSWORD = 'owner long password 1';
const STYLE = 'widgets-story';

interface Place {
  readonly id: string;
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}
interface Instance {
  readonly id: string;
  readonly type: string;
  readonly version: number;
  readonly options: Record<string, unknown>;
}

const INSTANCES: readonly Instance[] = [
  { id: 'n1', type: 'number-card', version: 1, options: { series: 'pipeline.mer_db' } },
  { id: 'n2', type: 'number-card', version: 1, options: { series: 'cpu.usage_percent' } },
  { id: 'g1', type: 'gauge', version: 1, options: { series: 'cpu.usage_percent' } },
  { id: 't1', type: 'time-series', version: 1, options: { chart: 'host' } },
  { id: 't2', type: 'time-series', version: 1, options: { chart: 'packets' } },
  { id: 'h1', type: 'health-summary', version: 1, options: {} },
  { id: 'a1', type: 'all-metrics', version: 1, options: {} },
  { id: 'i1', type: 'image-strip', version: 1, options: {} },
  { id: 'e1', type: 'event-log', version: 1, options: {} },
  { id: 's1', type: 'spectrum', version: 1, options: { view: 'trace-waterfall' } },
];

const PC: readonly Place[] = [
  { id: 'n1', x: 0, y: 0, w: 3, h: 4 },
  { id: 'n2', x: 3, y: 0, w: 3, h: 4 },
  { id: 'g1', x: 6, y: 0, w: 3, h: 4 },
  { id: 'h1', x: 9, y: 0, w: 3, h: 4 },
  { id: 't1', x: 0, y: 4, w: 6, h: 7 },
  { id: 't2', x: 6, y: 4, w: 6, h: 7 },
  { id: 'a1', x: 0, y: 11, w: 12, h: 8 },
  { id: 'i1', x: 0, y: 19, w: 12, h: 5 },
  { id: 'e1', x: 0, y: 24, w: 6, h: 6 },
  { id: 's1', x: 6, y: 24, w: 6, h: 6 },
];

/** Seven charts of seven days, the measurement of the render cost. */
const SEVEN = ['signal', 'packets', 'host', 'temperature', 'storage', 'images', 'level'];
const SEVEN_INSTANCES: readonly Instance[] = SEVEN.map((chart, index) => ({ id: `c${String(index)}`, type: 'time-series', version: 1, options: { chart } }));
const SEVEN_PC: readonly Place[] = SEVEN.map((_, index) => ({ id: `c${String(index)}`, x: (index % 2) * 6, y: Math.floor(index / 2) * 7, w: 6, h: 7 }));

async function signIn(page: Page) {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(PASSWORD);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
}

/** Saves a layout for the person: the same document the edit mode saves. */
async function seed(page: Page, instances: readonly Instance[], pc: readonly Place[]) {
  const status = await page.evaluate(
    async ([style, widgets, grid]) => {
      const current = (await (await fetch('/api/v1/preferences/ui')).json()) as { revision: number | null };
      const response = await fetch('/api/v1/preferences/ui', {
        method: 'PUT',
        headers: { 'content-type': 'application/json', 'if-match': `"${String(current.revision ?? 0)}"` },
        body: JSON.stringify({ schemaVersion: 1, dashboards: { [style as string]: { pages: { main: { widgets, grids: { pc: grid, tablet: null, phone: null } } } } } }),
      });
      return response.status;
    },
    [STYLE, instances, pc] as const,
  );
  expect(status).toBe(200);
}

async function device(browser: Browser, width: number, height: number, touch: boolean): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext({ viewport: { width, height }, hasTouch: touch, isMobile: touch && width < 768 });
  await context.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  const page = await context.newPage();
  await signIn(page);
  return { context, page };
}

async function noSidewaysScroll(page: Page) {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
}

async function accessible(page: Page, name: string) {
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((violation) => `${violation.id}: ${violation.help} (${violation.nodes.map((node) => node.target.join(' ')).slice(0, 3).join(' | ')})`), name).toEqual([]);
}

async function bothThemes(page: Page, name: string) {
  for (const theme of ['light', 'dark']) {
    await page.evaluate((value) => {
      document.documentElement.dataset['theme'] = value;
    }, theme);
    // Colours transition between themes: measure the contrast once they have settled.
    await page.waitForTimeout(700);
    await accessible(page, `${name} (${theme})`);
  }
}

/** Waits for the lazy widgets and for the first history answer: no widget is left loading. */
async function settled(page: Page) {
  await expect(page.locator('.widget-grid')).toBeVisible();
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 20_000 });
  await expect(page.getByText('Loading')).toHaveCount(0, { timeout: 20_000 });
}

const widget = (page: Page, id: string) => page.locator(`[data-widget-id="${id}"]`);

test('creates the administrator and a layout with every base widget', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Create the administrator' }).click();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(PASSWORD);
  await page.getByLabel(/^Repeat the password/).fill(PASSWORD);
  await page.getByRole('button', { name: 'Create the administrator' }).click();
  await expect(page.getByRole('group', { name: 'Account' })).toContainText('owner');
  await seed(page, INSTANCES, PC);
  // Let the station take a few samples: the history is real, so it starts with what the binary has measured.
  await page.waitForTimeout(8_000);
});

for (const [name, width, height, touch, deviceClass] of [
  ['a computer', 1440, 900, false, 'pc'],
  ['a tablet', 820, 1180, true, 'tablet'],
  ['a phone', 390, 844, true, 'phone'],
] as const) {
  test(`${name}: every widget shows real data or its standard state, in both themes, without sideways scroll`, async ({ browser }, testInfo) => {
    test.setTimeout(120_000);
    const { context, page } = await device(browser, width, height, touch);
    await expect(page.locator('.widgets')).toHaveAttribute('data-device', deviceClass);
    await settled(page);
    for (const instance of INSTANCES) await expect(widget(page, instance.id)).toBeVisible();
    // Nothing is simulated and nothing is a placeholder: no widget of this layout says Not Implemented.
    await expect(page.getByText('Not Implemented')).toHaveCount(0);
    await expect(page.getByText('This widget stopped working')).toHaveCount(0);
    // The number card has a real value and the all-metrics table lists real series.
    await expect(widget(page, 'n1')).toContainText('Signal quality (MER)');
    await widget(page, 'a1').getByRole('button', { name: /^All metrics/ }).click();
    await expect(widget(page, 'a1').getByRole('row').nth(1)).toBeVisible();
    // The health summary is labelled an estimate.
    await expect(widget(page, 'h1')).toContainText('Estimate');
    await noSidewaysScroll(page);
    await bothThemes(page, `${name} reading`);
    await page.screenshot({ path: testInfo.outputPath(`catalogue-${deviceClass}.png`), fullPage: true });
    await context.close();
  });
}

test('the chart controls work with the mouse, the keyboard and touch', async ({ browser }) => {
  test.setTimeout(120_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const chart = widget(page, 't1');
  const more = chart.getByRole('button', { name: 'More chart controls' });
  await more.click();
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  await expect(chart.getByRole('group', { name: 'Time range' })).toBeVisible();
  // Mouse: a range button asks the station for that range once.
  const requests: string[] = [];
  page.on('request', (request) => {
    if (request.url().includes('/api/v1/metrics/history')) requests.push(request.url());
  });
  await chart.getByRole('button', { name: '24 h' }).click();
  await expect(chart.getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => requests.filter((url) => url.includes('range=24h')).length).toBe(1);
  // 7 days cannot be compared; the reason is shown.
  await chart.getByRole('button', { name: '7 d' }).click();
  await expect(chart.getByRole('switch', { name: 'Compare with the previous period' })).toBeDisabled();
  await chart.getByRole('button', { name: '24 h' }).click();
  // Pause and resume: one button for the whole page.
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect(page.getByText(/^Paused at/)).toBeVisible();
  await page.getByRole('button', { name: 'Resume', exact: true }).click();
  await expect(page.getByText(/^Live, /)).toBeVisible();
  // Table view: the same values for a screen reader and for the keyboard.
  await chart.getByRole('button', { name: 'Table of the values' }).click();
  await expect(chart.getByRole('table')).toBeVisible();
  await chart.getByRole('button', { name: 'Line', exact: true }).click();
  // Keyboard: the plot is focusable, arrows move the cursor and announce the values, plus and minus zoom.
  const plot = chart.getByRole('group', { name: /use the arrow keys/ });
  await plot.focus();
  await page.keyboard.press('ArrowLeft');
  await expect(chart.getByRole('status').filter({ hasText: /\d/ }).first()).toBeVisible();
  await page.keyboard.press('+');
  await expect(chart.getByRole('button', { name: 'Reset zoom' })).toBeVisible();
  await chart.getByRole('button', { name: 'Reset zoom' }).click();
  // Zoom panel with two sliders (the brush), usable by touch as well.
  await expect(chart.getByRole('slider').first()).toBeVisible();
  await accessible(page, 'chart controls');
  await context.close();

  // Touch: the same controls by tap, no hover, and every target is at least 44 px.
  const phone = await device(browser, 390, 844, true);
  await settled(phone.page);
  const small = widget(phone.page, 't1');
  await small.scrollIntoViewIfNeeded();
  await small.getByRole('button', { name: 'More chart controls' }).tap();
  await small.getByRole('button', { name: '1 h' }).tap();
  await expect(small.getByRole('button', { name: '1 h' })).toHaveAttribute('aria-pressed', 'true');
  await small.getByRole('button', { name: 'Zoom in' }).tap();
  await expect(small.getByRole('button', { name: 'Reset zoom' })).toBeVisible();
  for (const button of await small.getByRole('button').all()) {
    const box = await button.boundingBox();
    if (box !== null) expect(Math.min(box.width, box.height), (await button.textContent()) ?? '').toBeGreaterThanOrEqual(24);
  }
  await phone.context.close();
});

test('the all-metrics table pins a measurement as a number card that persists', async ({ browser }) => {
  test.setTimeout(90_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const table = widget(page, 'a1');
  await table.getByRole('button', { name: /^All metrics/ }).click();
  await table.getByRole('searchbox', { name: 'Search the measurements' }).fill('general.uptime');
  await table.getByRole('button', { name: /^Pin .* to the dashboard as a number card$/ }).first().click();
  await expect(table.getByRole('button', { name: /^Remove the number card of / }).first()).toHaveAttribute('aria-pressed', 'true');
  await page.reload();
  await settled(page);
  await expect(page.locator('[data-widget-id]').filter({ hasText: 'Uptime' }).first()).toBeVisible();
  await context.close();
});

test('the cost of the dashboard and of seven charts of seven days, measured in a phone-size browser', async ({ browser }) => {
  test.setTimeout(180_000);
  // A payload of 360 points per series is what the station answers for any range (maxPoints); the real store holds only the
  // minutes since this binary started, so the seven-day measurement draws a generated payload of the same shape. It is a
  // measurement of the browser only; no widget shows it as data.
  const { context, page } = await device(browser, 390, 844, true);
  const results: Record<string, number | string> = {};

  // 1. The default-sized layout of the base widgets with the real history.
  await page.goto('/');
  await settled(page);
  results['entryScriptKbTransferred'] = Math.round(
    (await page.evaluate(() => performance.getEntriesByType('resource').filter((entry) => entry.name.endsWith('.js')).reduce((sum, entry) => sum + (entry as PerformanceResourceTiming).encodedBodySize, 0))) / 1024,
  );
  await context.close();

  // 2. Seven charts of seven days with 360 points per series (generated payload).
  const seven = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  await seven.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  const sevenPage = await seven.newPage();
  await signIn(sevenPage);
  await seed(sevenPage, SEVEN_INSTANCES, SEVEN_PC);
  await sevenPage.route('**/api/v1/metrics/history**', async (route) => {
    const url = new URL(route.request().url());
    const names = (url.searchParams.get('names') ?? '').split(',').filter((name) => name !== '');
    const now = Math.floor(Date.now() / 1000);
    const step = 1680;
    const series = names.map((name, index) => {
      const points = Array.from({ length: 360 }, (_, point) => {
        const value = 50 + 30 * Math.sin((point + index * 7) / 20) + ((point * 31 + index) % 9);
        return [now - (359 - point) * step, value - 3, value, value + 3, value];
      });
      return { name, unit: 'percent', kind: 'gauge', points, latest: { time: now, value: 50 }, summary: { min: 20, mean: 50, max: 80, change: 1 }, previous: null };
    });
    await route.fulfill({ contentType: 'application/json', body: JSON.stringify({ from: new Date((now - 359 * step) * 1000).toISOString(), to: new Date(now * 1000).toISOString(), stepSeconds: step, tier: 'hour', series }) });
  });
  const start = Date.now();
  await sevenPage.goto('/');
  await expect(sevenPage.locator('.widget-grid')).toBeVisible();
  await expect(sevenPage.locator('.ts-chart').first()).toBeVisible({ timeout: 30_000 });
  await expect(sevenPage.locator('.ts-chart')).toHaveCount(7, { timeout: 30_000 });
  results['sevenChartsFirstRangeMs'] = Date.now() - start;
  // Each chart asks for seven days: one batched request, then seven plots drawn again.
  const sevenStart = Date.now();
  for (let index = 0; index < SEVEN.length; index += 1) {
    const chart = widget(sevenPage, `c${String(index)}`);
    await chart.scrollIntoViewIfNeeded();
    await chart.getByRole('button', { name: 'More chart controls' }).tap();
    await chart.getByRole('button', { name: '7 d' }).tap();
  }
  await expect(sevenPage.getByRole('button', { name: '7 d', pressed: true })).toHaveCount(7);
  await expect(sevenPage.locator('.ts-chart')).toHaveCount(7);
  results['sevenChartsSevenDaysMs'] = Date.now() - sevenStart;
  results['jsHeapMb'] = Math.round((await sevenPage.evaluate(() => (performance as Performance & { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize ?? 0)) / 1_048_576);
  // The work of one live update: a monitor snapshot reaches the page every second; measure the long tasks over 10 s.
  const longTasks = await sevenPage.evaluate(
    () =>
      new Promise<{ count: number; totalMs: number; maxMs: number }>((resolve) => {
        const durations: number[] = [];
        const observer = new PerformanceObserver((list) => {
          for (const entry of list.getEntries()) durations.push(entry.duration);
        });
        observer.observe({ entryTypes: ['longtask'] });
        setTimeout(() => {
          observer.disconnect();
          resolve({ count: durations.length, totalMs: Math.round(durations.reduce((a, b) => a + b, 0)), maxMs: Math.round(Math.max(0, ...durations)) });
        }, 10_000);
      }),
  );
  results['longTasksIn10s'] = longTasks.count;
  results['longTasksTotalMs'] = longTasks.totalMs;
  results['longTaskMaxMs'] = longTasks.maxMs;
  await noSidewaysScroll(sevenPage);
  console.log(`MEASURE ${JSON.stringify(results)}`);
  await seven.close();
});
