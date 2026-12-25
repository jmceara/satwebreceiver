// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Browser, BrowserContext, Page } from '@playwright/test';

import { expect, startAdvanced, test } from './fixtures';

/**
 * The default dashboard, style D (task 410), against the real binary: load, edit, save and reload at the three sizes, in both
 * themes, with the page range, the choices a chart saves, the appearance menu and the presets. A fresh station has no image and
 * no pipeline, so the widgets show their real empty states; nothing here is seeded data.
 */

test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'dashboard-story', serverConfig: { schemaVersion: 1, general: { logLevel: 'information' } } });

const PASSWORD = 'owner long password 1';

/** The widgets of the owner preset, by the identifiers of the shipped layout. */
const OWNER = ['story', 'health', 'card-snr', 'card-images', 'card-ratio', 'card-lost', 'timeline', 'notices', 'chart-signal', 'actions', 'images', 'chart-packets', 'events', 'metrics'];

type Row = readonly (readonly [id: string, width: number])[];

/**
 * The rows of the approved mockup (docs/frontend/mockups/dashboard-mockup-d.html) at the three sizes: which widgets stand side by
 * side, the share of the width each takes and the height of the row in the mockup, in px (a row may be taller when its content is).
 */
const MOCKUP: Readonly<Record<'pc' | 'tablet' | 'phone', { readonly gap: number; readonly rows: readonly { readonly height: number; readonly cells: Row }[] }>> = {
  pc: {
    gap: 16,
    rows: [
      { height: 412, cells: [['story', 8 / 12], ['health', 4 / 12]] },
      { height: 158, cells: [['card-snr', 3 / 12], ['card-images', 3 / 12], ['card-ratio', 3 / 12], ['card-lost', 3 / 12]] },
      { height: 390, cells: [['timeline', 8 / 12], ['notices', 4 / 12]] },
      { height: 354, cells: [['chart-signal', 8 / 12], ['actions', 4 / 12]] },
      { height: 277, cells: [['images', 1]] },
      { height: 368, cells: [['chart-packets', 6 / 12], ['events', 6 / 12]] },
      { height: 62, cells: [['metrics', 1]] },
    ],
  },
  tablet: {
    gap: 16,
    rows: [
      { height: 412, cells: [['story', 1]] },
      { height: 226, cells: [['health', 1]] },
      { height: 158, cells: [['card-snr', 1 / 2], ['card-images', 1 / 2]] },
      { height: 158, cells: [['card-ratio', 1 / 2], ['card-lost', 1 / 2]] },
      { height: 286, cells: [['timeline', 1]] },
      { height: 226, cells: [['notices', 1]] },
      { height: 354, cells: [['chart-signal', 1]] },
      { height: 189, cells: [['actions', 1]] },
      { height: 277, cells: [['images', 1]] },
      { height: 368, cells: [['chart-packets', 1 / 2], ['events', 1 / 2]] },
      { height: 62, cells: [['metrics', 1]] },
    ],
  },
  phone: {
    gap: 12,
    rows: [
      // Without an image the story has no picture above its text.
      { height: 340, cells: [['story', 1]] },
      { height: 397, cells: [['health', 1]] },
      { height: 146, cells: [['card-snr', 1 / 2], ['card-images', 1 / 2]] },
      { height: 146, cells: [['card-ratio', 1 / 2], ['card-lost', 1 / 2]] },
      { height: 270, cells: [['timeline', 1]] },
      { height: 220, cells: [['notices', 1]] },
      { height: 350, cells: [['chart-signal', 1]] },
      { height: 317, cells: [['actions', 1]] },
      { height: 270, cells: [['images', 1]] },
      { height: 350, cells: [['chart-packets', 1]] },
      { height: 270, cells: [['events', 1]] },
      { height: 62, cells: [['metrics', 1]] },
    ],
  },
};

/** Fails when the page leaves the rows and the proportions of the mockup; the figures and the texts may differ. */
async function likeTheMockup(page: Page, deviceClass: 'pc' | 'tablet' | 'phone') {
  const { gap, rows } = MOCKUP[deviceClass];
  const measured = await page.evaluate(() => {
    const rect = (element: Element) => {
      const { left, top, width, height } = element.getBoundingClientRect();
      return { x: left, y: top + window.scrollY, width, height };
    };
    const grid = document.querySelector('.widget-grid');
    if (grid === null) throw new Error('no grid');
    const first = document.querySelector('[data-widget-id="card-snr"]');
    const style = first === null ? null : getComputedStyle(first);
    return {
      grid: rect(grid),
      boxes: Object.fromEntries([...document.querySelectorAll<HTMLElement>('[data-widget-id]')].map((element) => [element.dataset['widgetId'] ?? '', rect(element)])),
      radius: style?.borderTopLeftRadius,
      shadow: style?.boxShadow,
      scrolling: [...document.querySelectorAll<HTMLElement>('.widget-body')].filter((body) => /auto|scroll/.test(getComputedStyle(body).overflowY)).length,
    };
  });
  expect(measured.radius).toBe('18px');
  expect(measured.shadow).not.toBe('none');
  expect(measured.scrolling, 'boxes with a scroll of their own').toBe(0);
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
      // Never flatter than the mockup, and no taller than a longer text or a touch target makes it.
      expect(box.height, `${id}: height`).toBeGreaterThanOrEqual(height * 0.88);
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
  await expect(page.locator('.menu-user')).toContainText('owner');
});

for (const [name, width, height, touch, deviceClass, columns] of [
  ['a computer', 1440, 900, false, 'pc', 12],
  ['a tablet', 820, 1180, true, 'tablet', 6],
  ['a phone', 390, 844, true, 'phone', 2],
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
    // The header: range, pause and edit; the state of the pipelines in words; the story in its own box.
    await expect(page.getByRole('group', { name: 'Time range of the dashboard' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Edit dashboard' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    // The choice of the style is in view without opening anything, but for a phone, where it is in Configuration; the styles that do not exist yet cannot be chosen.
    const style = page.getByRole('combobox', { name: 'Dashboard style' });
    if (deviceClass === 'phone') await expect(style).toHaveCount(0);
    else {
      await expect(style).toBeVisible();
      await expect(style).toHaveValue('widgets-story');
      await expect(style.locator('option')).toHaveCount(4);
      await expect(style.locator('option:disabled')).toHaveCount(0);
    }
    await expect(page.getByText(/^Live, /)).toBeVisible();
    await expect(widget(page, 'story')).toContainText('No reception set up');
    await expect(widget(page, 'card-snr')).toContainText('SNR (estimated)');
    await noSidewaysScroll(page);
    await likeTheMockup(page, deviceClass);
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
  await widget(page, 'chart-signal').getByRole('button', { name: 'More chart controls' }).click();
  await expect(widget(page, 'chart-signal').getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => requests.some((url) => url.includes('range=24h'))).toBe(true);
  // The chart type is the chart's own choice and is saved with the layout.
  await widget(page, 'chart-signal').getByRole('button', { name: 'Area', exact: true }).click();
  await expect
    .poll(async () => {
      const answer = await page.evaluate(async () => (await (await fetch('/api/v1/preferences/ui')).json()) as { preferences: unknown });
      return JSON.stringify(answer.preferences);
    })
    .toContain('"kind":"area"');
  await page.reload();
  await settled(page);
  await expect(page.getByRole('group', { name: 'Time range of the dashboard' }).getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  await expect(widget(page, 'chart-signal').getByRole('button', { name: 'Area', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await context.close();
});

test('two fingers zoom a chart and one finger scrolls the page (task 433)', async ({ browser }) => {
  test.setTimeout(60_000);
  const { context, page } = await device(browser, 390, 844, true);
  // A fresh station has no signal: the answer of the history is made here, for this gesture check only.
  await page.route('**/api/v1/metrics/history?*', async (route) => {
    const names = (new URL(route.request().url()).searchParams.get('names') ?? '').split(',');
    const end = Math.floor(Date.now() / 60_000) * 60;
    const points = Array.from({ length: 60 }, (_, n) => [end - (59 - n) * 60, 10, 11, 12, 11 + (n % 3)]);
    const summary = { min: 10, mean: 11, max: 13, change: 0 };
    await route.fulfill({
      json: {
        from: new Date((end - 3600) * 1000).toISOString(),
        to: new Date(end * 1000).toISOString(),
        stepSeconds: 60,
        tier: 'fine',
        series: names.map((name) => ({ name, unit: 'dB', kind: 'gauge', points, latest: { time: end, value: 11 }, summary, previous: null })),
      },
    });
  });
  // The page asked for the history when it opened, before the answer above was in place.
  await page.reload();
  await settled(page);
  const chart = widget(page, 'chart-signal');
  // A second tap on the type shown opens the panel that has Reset zoom.
  await chart.locator('.hchart-types button[aria-pressed="true"]').tap();
  const plot = chart.locator('.u-over');
  // The chart is drawn again when its type is chosen: the one of before may go away in the middle.
  await expect(async () => {
    await plot.scrollIntoViewIfNeeded({ timeout: 1_000 });
  }).toPass();
  const box = await plot.boundingBox();
  if (box === null) throw new Error('the plot has no box');
  const y = box.y + box.height / 2;
  const at = (share: number) => ({ x: box.x + box.width * share, y });
  const session = await context.newCDPSession(page);
  const gesture = async (from: readonly number[], to: readonly number[], dy = 0) => {
    const points = (step: number) => from.map((share, id) => ({ ...at(share + (((to[id] ?? share) - share) * step) / 8), y: y + (dy * step) / 8, id }));
    await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: points(0) });
    for (let step = 1; step <= 8; step += 1) await session.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: points(step) });
    await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  };
  const reset = chart.getByRole('button', { name: 'Reset zoom' });
  await expect(reset).toHaveCount(0);
  await gesture([0.4, 0.6], [0.15, 0.85]);
  await expect(reset).toHaveCount(1);
  expect(await page.evaluate(() => window.visualViewport?.scale)).toBe(1);
  // Pinched back past the whole range, the zoom is gone.
  await gesture([0.05, 0.95], [0.45, 0.55]);
  await expect(reset).toHaveCount(0);
  const top = () => page.evaluate(() => document.scrollingElement?.scrollTop ?? 0);
  const before = await top();
  await gesture([0.5], [0.5], -120);
  await expect.poll(top).not.toBe(before);
  await expect(reset).toHaveCount(0);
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

test('the theme button changes the theme for the person and it holds after a reload', async ({ browser }) => {
  test.setTimeout(90_000);
  const { context, page } = await device(browser, 1440, 900, false);
  await settled(page);
  await page.getByRole('banner').getByRole('button', { name: 'Switch to the dark theme' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.waitForTimeout(2_500);
  await page.reload();
  await settled(page);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.getByRole('banner').getByRole('button', { name: 'Switch to the light theme' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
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
