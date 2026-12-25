// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext, Page } from '@playwright/test';

import { MODULES } from '../src/app/modules';
import { expect, test } from './fixtures';
import { syntheticDataFunction, writeFixtureStore, writeScanProduct } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'mobile-layout' });

/**
 * Route audit on a 360 px wide touch screen (task 225): every route of the module registry, in both
 * themes, has no horizontal page scroll, touch targets of at least 44 x 44 px (or an entry in
 * `EXCEPTIONS` with its reason) and no automated accessibility violation. The list of routes comes from
 * the registry, so a module added later is checked without changing this file.
 */
test.use({ viewport: { width: 360, height: 740 }, hasTouch: true, isMobile: true });

const MIN_TARGET = 44;

/**
 * Controls that may be smaller than 44 x 44 px, with the reason. The match is a CSS selector tested
 * with `Element.matches`; keep the list short and specific.
 */
const EXCEPTIONS: readonly { readonly selector: string; readonly reason: string }[] = [
  {
    selector: 'p a, li > a:not(.nav-item), td a, dd a, .field-help a, .alert a',
    reason: 'A link inside a sentence or table cell is inline text (WCAG 2.5.8 inline exception); the line height is its target.',
  },
  {
    selector: '.visually-hidden, .skip-link:not(:focus)',
    reason: 'Hidden until focused; it is not a touch target while hidden.',
  },
];

/** The Simple mode in its own frame (task 439). */
const SIMPLE_SCREENS = ['/simple', '/simple/antenna', '/simple/antenna/align', '/simple/antenna/phone', '/simple/first-picture', '/simple/settings'];

const THEMES = ['light', 'dark'] as const;

async function auditTargets(page: Page): Promise<string[]> {
  return page.evaluate(
    ({ min, exceptions }) => {
      const controls = document.querySelectorAll<HTMLElement>(
        'button, a[href], [role="button"], input:not([type="hidden"]), select, textarea',
      );
      const offenders: string[] = [];
      for (const element of controls) {
        const style = getComputedStyle(element);
        if (style.visibility === 'hidden' || style.display === 'none') continue;
        if (element.closest('[hidden], [inert]') !== null) continue;
        let box = element.getBoundingClientRect();
        if (box.width === 0 || box.height === 0) continue;
        // A checkbox or radio inside its label: the label is the target the finger takes.
        const label = element instanceof HTMLInputElement && /^(checkbox|radio)$/.test(element.type) ? element.closest('label') : null;
        if (label !== null) box = label.getBoundingClientRect();
        // A visually hidden control (1 px clip) is not on screen.
        if (box.width <= 1 || box.height <= 1) continue;
        if (box.width >= min && box.height >= min) continue;
        if (exceptions.some((selector) => element.matches(selector))) continue;
        const name = (element.getAttribute('aria-label') ?? element.textContent).trim().slice(0, 30);
        offenders.push(
          `${element.tagName.toLowerCase()}${element.className === '' ? '' : `.${element.className.split(' ').join('.')}`} "${name}" ${String(Math.round(box.width))}x${String(Math.round(box.height))}`,
        );
      }
      return offenders;
    },
    { min: MIN_TARGET, exceptions: EXCEPTIONS.map((exception) => exception.selector) },
  );
}

for (const theme of THEMES) {
  test.describe(`mobile layout, ${theme} theme`, () => {
    test.beforeEach(async ({ page }) => {
      await page.addInitScript((value) => {
        window.localStorage.setItem('swr.theme', value);
      }, theme);
    });

    for (const path of [...MODULES.map((module) => module.path), ...SIMPLE_SCREENS]) {
      test(`${path} fits 360 px with touch-sized targets`, async ({ page }) => {
        await page.goto(path);
        await expect(page.locator('main#main-content')).toBeVisible();
        await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
        // Let loading states settle: the page shows a result (or an error) and no spinner.
        await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });

        const overflow = await page.evaluate(() => ({
          scroll: document.documentElement.scrollWidth,
          inner: window.screen.width,
        }));
        expect(overflow.scroll, 'horizontal page scroll').toBeLessThanOrEqual(overflow.inner);

        expect(await auditTargets(page), 'controls smaller than 44 x 44 px').toEqual([]);

        const results = await new AxeBuilder({ page }).analyze();
        expect(results.violations.map((violation) => `${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).join(', ')}`)).toEqual([]);
      });
    }
  });
}

test.describe('collection screens on a 360 px touch screen (task 326)', () => {
  test('Plugin Manager opens in levels without any setting and every level passes the audit', async ({ page }) => {
    await page.goto('/plugin-manager');
    const surface = page.locator('[data-style="levels"]');
    await expect(surface).toBeVisible();
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });

    const audit = async (label: string) => {
      const overflow = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, inner: window.screen.width }));
      expect(overflow.scroll, `${label}: horizontal page scroll`).toBeLessThanOrEqual(overflow.inner);
      expect(await auditTargets(page), `${label}: controls smaller than 44 x 44 px`).toEqual([]);
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations.map((violation) => `${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).join(', ')}`), label).toEqual([]);
    };

    // Level 0: the list of plugins.
    await expect(surface.locator('[data-level="0"]')).toBeVisible();
    await audit('level 0');

    // Level 1: the first plugin, with Information and More.
    await surface.locator('.levels-row').first().click();
    await expect(surface.locator('[data-level="1"]')).toBeVisible();
    await expect(page.getByRole('heading', { level: 3, name: 'Information' })).toBeVisible();
    await audit('level 1');

    // Level 2: the first row of More; level 3 when it is a Settings section with a group.
    await page.locator('[aria-labelledby="levels-more"] .levels-row').first().click();
    await expect(surface.locator('[data-level="2"]')).toBeVisible();
    await audit('level 2');
    await page.getByRole('link', { name: /^Back to / }).click();
    await expect(surface.locator('[data-level="1"]')).toBeVisible();

    // The back link of level 1 returns to the list.
    await page.getByRole('link', { name: /^Back to / }).click();
    await expect(surface.locator('[data-level="0"]')).toBeVisible();
  });
});

/** The audit of one screen on the phone: no horizontal scroll, touch-sized targets, no accessibility violation. */
async function auditScreen(page: Page, label: string): Promise<void> {
  const overflow = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, inner: window.screen.width }));
  expect(overflow.scroll, `${label}: horizontal page scroll`).toBeLessThanOrEqual(overflow.inner);
  expect(await auditTargets(page), `${label}: controls smaller than 44 x 44 px`).toEqual([]);
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((violation) => `${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).join(', ')}`), label).toEqual([]);
}

for (const theme of THEMES) {
  test.describe(`full-screen field views on a 360 px touch screen, ${theme} theme (tasks 334 and 335)`, () => {
    test.beforeEach(async ({ page }) => {
      await page.addInitScript((value) => {
        window.localStorage.setItem('swr.theme', value);
      }, theme);
    });

    test('the Point view covers the screen, stays dark, and passes the audit with its sheet open', async ({ page }) => {
      await page.goto('/antenna-alignment');
      await page.getByRole('tab', { name: 'Phone' }).click();
      await page.getByTestId('phone-open-field').click();
      const view = page.getByTestId('field-view');
      await expect(view).toBeVisible();
      await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });

      // A fixed layer over the whole viewport, with no application menu, dark whatever the theme.
      const box = await view.boundingBox();
      expect(box).not.toBeNull();
      expect(Math.round(box?.width ?? 0)).toBe(360);
      expect(Math.round(box?.height ?? 0)).toBe(740);
      expect(await view.evaluate((node) => getComputedStyle(node).backgroundColor)).toBe('rgb(11, 14, 20)');
      await auditScreen(page, 'point view');

      await page.getByTestId('field-point-calibrate').click();
      await expect(page.getByRole('dialog', { name: 'Calibration' })).toBeVisible();
      await auditScreen(page, 'point view with the calibration sheet');
      await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();

      // The X leaves the view and the Phone tab comes back.
      await page.getByTestId('field-view-exit').click();
      await expect(view).toBeHidden();
      await expect(page.getByRole('tab', { name: 'Phone', selected: true })).toBeVisible();
    });

    test('the Signal view covers the screen, stays dark, and passes the audit with its options sheet open', async ({ page }) => {
      // This station has no receiver: the view says so inside the same shell (the states with a receiver are in antenna-field.spec.ts).
      await page.goto('/antenna-alignment');
      await page.getByRole('tab', { name: 'Signal' }).click();
      await page.getByRole('button', { name: 'Field mode' }).click();
      const view = page.getByTestId('field-view');
      await expect(view).toBeVisible();
      await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });

      const box = await view.boundingBox();
      expect(Math.round(box?.width ?? 0)).toBe(360);
      expect(Math.round(box?.height ?? 0)).toBe(740);
      expect(await view.evaluate((node) => getComputedStyle(node).backgroundColor)).toBe('rgb(11, 14, 20)');
      await auditScreen(page, 'signal view');

      // The options sheet, when the view offers it in this state.
      const options = page.getByTestId('field-options');
      if ((await options.count()) > 0) {
        await options.click();
        await expect(page.getByRole('dialog')).toBeVisible();
        await auditScreen(page, 'signal view with the options sheet');
        await page.getByRole('dialog').getByRole('button', { name: 'Close' }).first().click();
      }

      // The X leaves the view and the Signal tab comes back.
      await page.getByTestId('field-view-exit').click();
      await expect(view).toBeHidden();
      await expect(page.getByRole('tab', { name: 'Signal', selected: true })).toBeVisible();
    });
  });
}

test.describe('the satellites of Antenna Alignment on a 360 px touch screen (task 341)', () => {
  test('the Satellite tab, a satellite, its orbital elements and the Orbit tab pass the audit at their addresses', async ({ page }) => {
    await page.goto('/antenna-alignment/satellite');
    const surface = page.locator('[data-style="levels"]');
    await expect(surface).toBeVisible();
    await expect(page.getByRole('tab', { name: 'Satellite', selected: true })).toBeVisible();
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
    await auditScreen(page, 'satellite list');

    // A satellite opened from the list has its own address under the tab.
    await surface.locator('.levels-row').first().click();
    await expect(surface.locator('[data-level="1"]')).toBeVisible();
    await expect(page).toHaveURL(/\/antenna-alignment\/satellite\/[^/]+$/u);
    await auditScreen(page, 'satellite');

    await page.goto(`${new URL(page.url()).pathname}/elements`);
    await expect(surface.locator('[data-level="2"]')).toBeVisible();
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
    await auditScreen(page, 'orbital elements');

    await page.goto('/antenna-alignment/orbit');
    await expect(page.getByTestId('orbit-moved')).toBeVisible();
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
    await auditScreen(page, 'orbit tab');
  });
});

test.describe('the table and page styles on a 360 px touch screen (tasks 331 and 332)', () => {
  const choose = async (page: Page, style: string) => {
    await page.addInitScript((value) => {
      window.localStorage.setItem('swr.layoutStyle', value);
    }, style);
    await page.goto('/plugin-manager');
    await expect(page.locator(`[data-style="${style}"]`)).toBeVisible();
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
  };

  test('the table keeps state, name and open button; the panel takes the whole width and passes the audit', async ({ page }) => {
    await choose(page, 'table-panel');
    await auditScreen(page, 'table');
    const visible = await page.locator('.collection-table th').evaluateAll((cells) => cells.filter((cell) => getComputedStyle(cell).display !== 'none').length);
    expect(visible, 'columns kept on a phone: state, name, open').toBe(3);

    await page.locator('.collection-table-name').first().click();
    const panel = page.getByRole('dialog');
    await expect(panel).toBeVisible();
    const box = await panel.boundingBox();
    expect(Math.round(box?.width ?? 0), 'panel width').toBe(360);
    await auditScreen(page, 'panel');
    if ((await page.getByRole('tab', { name: 'Settings' }).count()) > 0) {
      await page.getByRole('tab', { name: 'Settings' }).click();
      await auditScreen(page, 'panel settings');
    }
    await page.keyboard.press('Escape');
    await expect(panel).toHaveCount(0);
    await expect(page.locator('.collection-table-name').first()).toBeFocused();
  });

  test('the list, the page and the choice of group pass the audit', async ({ page }) => {
    await choose(page, 'item-page');
    await auditScreen(page, 'list');
    await page.locator('.page-row').first().click();
    await expect(page.locator('[data-view="page"]')).toBeVisible();
    await auditScreen(page, 'page');
    if ((await page.getByRole('tab', { name: 'Settings' }).count()) > 0) {
      await page.getByRole('tab', { name: 'Settings' }).click();
      await auditScreen(page, 'page settings');
    }
    await page.getByRole('link', { name: /^Back to / }).click();
    await expect(page.locator('[data-view="list"]')).toBeVisible();
  });
});

test.describe('configuration menu on a 360 px touch screen', () => {
  test('every section button is fully on screen and no two buttons overlap', async ({ page }) => {
    // Advanced mode lists every section of Configuration, the longest menu.
    await page.addInitScript(() => {
      window.localStorage.setItem('swr.interfaceMode', 'advanced');
    });
    await page.goto('/configuration');
    const nav = page.getByRole('navigation').filter({ has: page.locator('.section-nav-item') });
    await expect(nav).toBeVisible();
    const boxes = await nav.locator('.section-nav-item').evaluateAll((items) =>
      items.map((item) => {
        const box = item.getBoundingClientRect();
        return {
          name: item.textContent,
          left: box.left,
          right: box.right,
          top: box.top,
          bottom: box.bottom,
          clipped: item.scrollWidth > item.clientWidth,
        };
      }),
    );
    expect(boxes.length).toBeGreaterThan(8);
    const inner = await page.evaluate(() => window.screen.width);
    for (const box of boxes) {
      expect(box.left, `${box.name} left edge`).toBeGreaterThanOrEqual(0);
      expect(box.right, `${box.name} right edge`).toBeLessThanOrEqual(inner);
      expect(box.clipped, `${box.name} text clipped`).toBe(false);
    }
    for (const [index, a] of boxes.entries()) {
      for (const b of boxes.slice(index + 1)) {
        const overlap = a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        expect(overlap, `${a.name} overlaps ${b.name}`).toBe(false);
      }
    }
  });
});

test.describe('installable web app', () => {
  test('serves a manifest with its fields, its icons and the links of the page', async ({ page, request }) => {
    await page.goto('/');
    await expect(page.locator('link[rel="manifest"]')).toHaveAttribute('href', '/manifest.webmanifest');
    await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute('content', /^#[0-9A-Fa-f]{6}$/);
    await expect(page.locator('link[rel="apple-touch-icon"]')).toHaveAttribute('href', /apple-touch-icon-180\.png$/);

    const fetched = await page.evaluate(async () => {
      const response = await fetch('/manifest.webmanifest');
      return { type: response.headers.get('content-type'), body: (await response.json()) as Record<string, unknown> };
    });
    expect(fetched.type).toBe('application/manifest+json');
    const manifest = fetched.body as {
      name: string;
      short_name: string;
      start_url: string;
      scope: string;
      display: string;
      theme_color: string;
      background_color: string;
      icons: { src: string; sizes: string; type: string; purpose: string }[];
    };
    expect(manifest).toMatchObject({ name: 'SatWebReceiver', short_name: 'SatWeb', start_url: '/', scope: '/', display: 'standalone' });
    expect(manifest.theme_color).toMatch(/^#[0-9A-Fa-f]{6}$/);
    expect(manifest.background_color).toMatch(/^#[0-9A-Fa-f]{6}$/);
    expect(manifest.icons.map((icon) => `${icon.sizes} ${icon.purpose}`).sort()).toEqual(['192x192 any', '512x512 any', '512x512 maskable']);
    for (const icon of manifest.icons) {
      const response = await request.get(icon.src);
      expect(response.status(), icon.src).toBe(200);
      expect(response.headers()['content-type']).toBe(icon.type);
    }
    expect((await request.get('/icons/apple-touch-icon-180.png')).status()).toBe(200);
  });
});

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

/** A touch swipe made of real touch events (the browser turns them into pointer events). */
async function swipe(page: Page, from: { x: number; y: number }, to: { x: number; y: number }): Promise<void> {
  const session = await page.context().newCDPSession(page);
  await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [from] });
  for (let step = 1; step <= 4; step += 1) {
    const point = { x: from.x + ((to.x - from.x) * step) / 4, y: from.y + ((to.y - from.y) * step) / 4 };
    await session.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [point] });
  }
  await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await session.detach();
}

test.describe('images on a 360 px touch screen', () => {
  test.describe.configure({ mode: 'serial' });

  test('the gallery keeps two columns, fits, and opens the filters in a dialog', async ({ page, request, server }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);
    await page.goto('/image-gallery');
    await expect(page.locator('.thumb-card')).toHaveCount(24);
    const lefts = await page.locator('.thumb-card').evaluateAll((cards) => new Set(cards.map((card) => Math.round(card.getBoundingClientRect().left))).size);
    expect(lefts, 'columns of the thumbnail grid').toBe(2);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.screen.width);
    expect(overflow).toBeLessThanOrEqual(0);
    expect(await auditTargets(page)).toEqual([]);

    await page.getByRole('button', { name: /^Filters/ }).click();
    const dialog = page.getByRole('dialog', { name: 'Filters' });
    await expect(dialog).toBeVisible();
    expect(await auditTargets(page)).toEqual([]);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations.map((violation) => violation.id)).toEqual([]);
    await dialog.getByRole('button', { name: 'Close' }).last().click();
    await expect(dialog).toHaveCount(0);
  });

  test('the viewer swipes to the next and previous image and toggles zoom with a double tap', async ({ page, request, server }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);
    await page.goto('/image-gallery');
    await page.locator('.thumb-card').first().getByRole('link').click();
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
    await expect(page.getByText(/^Image 1 of \d+$/)).toBeVisible();
    expect(await auditTargets(page)).toEqual([]);

    // On a phone the toolbar is above the picture: bring the picture into view, then use its place on screen.
    const stageBox = async () => {
      await page.locator('.viewer-stage').scrollIntoViewIfNeeded();
      const box = await page.locator('.viewer-stage').boundingBox();
      if (box === null) throw new Error('the viewer area is not on screen');
      const top = Math.max(box.y, 0);
      return { x: box.x, width: box.width, top, height: Math.min(box.y + box.height, 700) - top };
    };
    const swipeAcross = async (direction: 'left' | 'right' | 'down') => {
      const area = await stageBox();
      const middle = area.top + area.height / 2;
      const [from, to] =
        direction === 'left'
          ? [{ x: area.x + area.width * 0.8, y: middle }, { x: area.x + area.width * 0.2, y: middle }]
          : direction === 'right'
            ? [{ x: area.x + area.width * 0.2, y: middle }, { x: area.x + area.width * 0.8, y: middle }]
            : [{ x: area.x + area.width / 2, y: area.top + area.height * 0.2 }, { x: area.x + area.width / 2, y: area.top + area.height * 0.8 }];
      await swipe(page, from, to);
    };
    await swipeAcross('left');
    await expect(page.getByText(/^Image 2 of \d+$/)).toBeVisible();
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
    await swipeAcross('right');
    await expect(page.getByText(/^Image 1 of \d+$/)).toBeVisible();
    // A vertical movement does not leave the image.
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
    await swipeAcross('down');
    await expect(page.getByText(/^Image 1 of \d+$/)).toBeVisible();

    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
    const level = page.locator('.viewer-zoom-level');
    const fitText = await level.textContent();
    const area = await stageBox();
    const at = { x: area.x + area.width / 2, y: area.top + area.height / 2 };
    await page.touchscreen.tap(at.x, at.y);
    await page.touchscreen.tap(at.x, at.y);
    await expect(level).toHaveText('100 %');
    await page.touchscreen.tap(at.x, at.y);
    await page.touchscreen.tap(at.x, at.y);
    await expect(level).toHaveText(fitText ?? '');
  });
  for (const theme of THEMES) {
    test(`the RGB composition screen and the colour versions fit 360 px, ${theme} theme`, async ({ page, request, server }) => {
      // A scan of three channels (one at half size) with the data function a gradient needs, and the two kinds of colour version made from it.
      const scan = [
        { name: 'phone-13.png', channel: '13', time: '2026-11-09T12:00:00Z', width: 250, height: 170, seed: 1 },
        { name: 'phone-02.png', channel: '2', time: '2026-11-09T12:00:05Z', width: 250, height: 170, seed: 2 },
        { name: 'phone-07.png', channel: '7', time: '2026-11-09T12:00:10Z', width: 125, height: 85, seed: 3 },
      ];
      for (const product of scan) writeScanProduct(server.dataDir, { ...product, dataFunction: syntheticDataFunction() });
      await reindex(request, server.url);
      const all = ((await (await request.get('/api/v1/products?limit=200')).json()) as { items: { id: string; channel: string | null; time: string; productType: string }[] }).items;
      const idOf = (channel: string): string => all.find((item) => item.productType !== 'enhanced' && item.channel === channel && item.time.startsWith('2026-11-09T12:00'))?.id ?? '';
      const headers = { Origin: server.url };
      const gradient = await request.post(`/api/v1/products/${idOf('13')}/enhancements`, {
        headers,
        data: { chain: [{ id: 'gradient', parameters: { preset: 'goestools-ir' } }] },
      });
      expect([200, 201], await gradient.text()).toContain(gradient.status());
      const catalog = (await (await request.get('/api/v1/image-compositions')).json()) as { examples: { id: string; recipe: unknown }[] };
      const example = catalog.examples.find((item) => item.id === 'visible-infrared-2-13');
      const composed = await request.post('/api/v1/compositions', {
        headers,
        data: { recipe: example?.recipe, sources: { red: idOf('2'), green: idOf('2'), blue: idOf('13') } },
      });
      expect([200, 201], await composed.text()).toContain(composed.status());
      const stored = ((await composed.json()) as { version: { id: string } }).version.id;
      const colourVersion = ((await (await request.get(`/api/v1/products/${idOf('13')}/enhancements`)).json()) as { items: { id: string; derivation: string }[] }).items.find(
        (item) => item.derivation === 'chain',
      )?.id;
      expect(colourVersion).toBeDefined();

      await page.addInitScript((value) => {
        window.localStorage.setItem('swr.theme', value);
      }, theme);
      const check = async (label: string): Promise<void> => {
        await expect(page.locator('main#main-content')).toBeVisible();
        await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
        await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
        const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.screen.width);
        expect(overflow, `${label}: horizontal page scroll`).toBeLessThanOrEqual(0);
        expect(await auditTargets(page), `${label}: controls smaller than 44 x 44 px`).toEqual([]);
        const results = await new AxeBuilder({ page }).analyze();
        expect(results.violations.map((violation) => `${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).join(', ')}`), label).toEqual([]);
      };

      // The composition mode with a recipe, its three roles found, the preview and the steps of a role open.
      await page.goto(`/image-enhancement?product=${idOf('13')}`);
      await page.getByRole('tab', { name: 'RGB composition' }).click();
      await page.getByLabel('Recipe', { exact: true }).selectOption('example:visible-infrared-2-13');
      await expect(page.locator('section[data-role="blue"] .composition-status')).toHaveAttribute('data-status', 'found');
      await expect(page.getByRole('img', { name: /^Preview of the RGB composition/ })).toBeVisible({ timeout: 20_000 });
      await page.getByRole('button', { name: 'Adjust Red' }).click();
      await check('composition screen');
      // With a refused role (the example for 7, 13 and 15 has no channel 15 here) the reasons are on screen too.
      await page.getByLabel('Recipe', { exact: true }).selectOption('example:ir-plain-7-8-9');
      await expect(page.locator('section[data-role="green"] .composition-status')).toHaveAttribute('data-status', 'missing');
      await check('composition screen with missing roles');
      // The saved versions of the screen list both colour versions.
      await page.goto(`/image-enhancement?product=${idOf('13')}`);
      await expect(page.locator('ul.enhance-versions > li.enhance-version')).toHaveCount(2);
      await check('saved versions');

      // A colour version and a composition in the viewer.
      for (const id of [colourVersion ?? '', stored]) {
        await page.goto(`/image-viewer?product=${id}`);
        await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
        await expect(page.getByText(/This is a colour version/)).toBeVisible();
        await check(`viewer of ${id}`);
      }
    });
  }
});
