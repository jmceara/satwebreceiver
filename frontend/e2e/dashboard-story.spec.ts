// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Browser, BrowserContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * The default dashboard, style D (task 410), against the real binary: load, edit, save and reload at the three sizes, in both
 * themes, with the page range, the choices a chart saves, the appearance menu and the presets. A fresh station has no image and
 * no pipeline, so the widgets show their real empty states; nothing here is seeded data.
 */

test.describe.configure({ mode: 'serial' });
test.use({ serverTag: 'dashboard-story', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const PASSWORD = 'owner long password 1';

/** The widgets of the owner preset, by the identifiers of the shipped layout. */
const OWNER = ['story', 'notices', 'images', 'timeline', 'events', 'card-mer', 'card-images', 'card-ratio', 'card-lost', 'chart-signal', 'health', 'chart-packets', 'chart-images'];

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
  const page = await context.newPage();
  await signIn(page);
  return { context, page };
}

const widget = (page: Page, id: string) => page.locator(`[data-widget-id="${id}"]`);

/** Waits for the lazy widgets and for the first history answer: no widget is left loading. */
async function settled(page: Page) {
  await expect(page.locator('.widget-grid')).toBeVisible();
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 20_000 });
  await expect(page.getByText('Loading')).toHaveCount(0, { timeout: 20_000 });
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

test('creates the administrator', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Create the administrator' }).click();
  await page.getByLabel(/^User name/).fill('owner');
  await page.getByLabel(/^Password/).fill(PASSWORD);
  await page.getByLabel(/^Repeat the password/).fill(PASSWORD);
  await page.getByRole('button', { name: 'Create the administrator' }).click();
  await expect(page.getByRole('group', { name: 'Account' })).toContainText('owner');
});

for (const [name, width, height, touch, deviceClass, columns] of [
  ['a computer', 1440, 900, false, 'pc', 12],
  ['a tablet', 820, 1180, true, 'tablet', 6],
  ['a phone', 390, 844, true, 'phone', 1],
] as const) {
  test(`${name}: a new person sees style D with real data or standard states, in both themes, without sideways scroll`, async ({ browser }, testInfo) => {
    test.setTimeout(120_000);
    const { context, page } = await device(browser, width, height, touch);
    await expect(page.locator('.widgets')).toHaveAttribute('data-device', deviceClass);
    await settled(page);
    await expect(page.locator('.widget-grid')).toHaveCSS('grid-template-columns', new RegExp(`^(\\d+(\\.\\d+)?px ?){${String(columns)}}$`));
    // Every widget of the owner preset is there that the person may see (the station has no alert rule to hide the notices).
    for (const id of OWNER) await expect(widget(page, id)).toBeAttached();
    await expect(page.getByText('Not Implemented')).toHaveCount(0);
    await expect(page.getByText('This widget stopped working')).toHaveCount(0);
    // The header: range, appearance and edit; the state of the pipelines in words; the story in its own box.
    await expect(page.getByRole('group', { name: 'Time range of the dashboard' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Appearance' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Edit dashboard' })).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: /pipeline/i }).first()).toBeVisible();
    await expect(widget(page, 'story')).toContainText('Station story');
    await expect(widget(page, 'card-mer')).toContainText('Signal quality (MER)');
    await noSidewaysScroll(page);
    await bothThemes(page, `${name} reading`);
    await page.screenshot({ path: testInfo.outputPath(`story-${deviceClass}.png`), fullPage: true });
    await context.close();
  });
}

test('the page range is kept, the charts follow it and a chart saves its own type', async ({ browser }) => {
  test.setTimeout(120_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  const requests: string[] = [];
  page.on('request', (request) => {
    if (request.url().includes('/api/v1/metrics/history')) requests.push(request.url());
  });
  const range = page.getByRole('group', { name: 'Time range of the dashboard' });
  await range.getByRole('button', { name: '24 h' }).click();
  await expect(range.getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await expect(widget(page, 'chart-signal').getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => requests.some((url) => url.includes('range=24h'))).toBe(true);
  // The chart type is the chart's own choice and is saved with the layout.
  await widget(page, 'chart-signal').getByRole('combobox', { name: 'Chart type' }).selectOption('area');
  await expect
    .poll(async () => {
      const answer = await page.evaluate(async () => (await (await fetch('/api/v1/preferences/ui')).json()) as { preferences: unknown });
      return JSON.stringify(answer.preferences);
    })
    .toContain('"kind":"area"');
  await page.reload();
  await settled(page);
  await expect(page.getByRole('group', { name: 'Time range of the dashboard' }).getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await expect(widget(page, 'chart-signal').getByRole('combobox', { name: 'Chart type' })).toHaveValue('area');
  await context.close();
});

test('edit, apply the minimal preset, save and reload; then reset to the default', async ({ browser }) => {
  test.setTimeout(120_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await expect(page.getByText('Editing the dashboard for a computer')).toBeVisible();
  await page.getByRole('button', { name: 'Add widget' }).click();
  await page.getByRole('tab', { name: 'Presets' }).click();
  await page.getByRole('button', { name: 'Apply' }).nth(2).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Apply' }).click();
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.locator('[data-widget-id]')).toHaveCount(3);
  await page.reload();
  await settled(page);
  await expect(page.locator('[data-widget-id]')).toHaveCount(3);
  await expect(widget(page, 'story')).toBeVisible();
  await expect(widget(page, 'timeline')).toBeVisible();
  // Reset restores the default of the style.
  await page.getByRole('button', { name: 'Edit dashboard' }).click();
  await page.getByRole('button', { name: 'Reset layout' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Reset' }).click();
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.locator('[data-widget-id]')).toHaveCount(OWNER.length);
  await context.close();
});

test('the appearance menu changes the theme for the person and it holds after a reload', async ({ browser }) => {
  test.setTimeout(90_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  await page.getByRole('button', { name: 'Appearance' }).click();
  const panel = page.getByRole('group', { name: 'Appearance' });
  await expect(panel.getByLabel('Dashboard style')).toBeVisible();
  await expect(panel.getByLabel('Density')).toBeVisible();
  await panel.getByLabel('Theme').selectOption('dark');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.waitForTimeout(2_500);
  await page.reload();
  await settled(page);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.getByRole('button', { name: 'Appearance' }).click();
  await page.getByRole('group', { name: 'Appearance' }).getByLabel('Theme').selectOption('light');
  await context.close();
});

test('the cost of the default dashboard, measured in a phone-size browser', async ({ browser }) => {
  test.setTimeout(120_000);
  const { context, page } = await device(browser, 390, 844, true);
  const start = Date.now();
  await page.goto('/');
  await settled(page);
  const results: Record<string, number> = { drawnMs: Date.now() - start };
  results['scriptKbTransferred'] = Math.round(
    (await page.evaluate(() => performance.getEntriesByType('resource').filter((entry) => entry.name.endsWith('.js')).reduce((sum, entry) => sum + (entry as PerformanceResourceTiming).encodedBodySize, 0))) / 1024,
  );
  results['jsHeapMb'] = Math.round((await page.evaluate(() => (performance as Performance & { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize ?? 0)) / 1_048_576);
  // A monitor snapshot reaches the page every second: the long tasks over 10 s are the work of the live updates.
  const longTasks = await page.evaluate(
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
  console.log(`MEASURE ${JSON.stringify(results)}`);
  await context.close();
});
