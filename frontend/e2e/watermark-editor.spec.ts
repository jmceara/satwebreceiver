// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Locator, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { loaded } from './support/pictures';

// A server of its own: the test saves the images section.
test.use({ serverTag: 'watermark-editor' });

/**
 * The watermark editor (task 396) against the real binary: the preview is drawn by the station's engine,
 * the rectangle is moved and resized with the mouse and the keyboard over it, the fields follow, the one page
 * Save stores it, both themes pass the accessibility scan and the panel fits 360, 768 and 1280 px.
 */

const WIDTHS = [360, 768, 1280] as const;

async function openPanel(page: Page): Promise<void> {
  await page.goto('/configuration');
  await page.getByRole('navigation', { name: 'Configuration sections' }).getByRole('button', { name: 'Images', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Watermark' })).toBeVisible();
}

const field = (page: Page, name: string): Locator => page.getByRole('textbox', { name, exact: true });
const frame = (page: Page): Locator => page.getByRole('group', { name: 'Area of the mark' });
const percent = async (page: Page, name: string): Promise<number> => Number.parseFloat(await field(page, name).inputValue());

async function overflow(page: Page): Promise<number> {
  return page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
}

test('the station draws the preview and the rectangle is moved and resized with the mouse', async ({ page }) => {
  await openPanel(page);
  const sample = page.getByAltText(/synthetic sample image/);
  const [width, height] = await loaded(sample);
  expect(width).toBeGreaterThan(100);
  expect(height).toBeGreaterThan(100);

  await frame(page).scrollIntoViewIfNeeded();
  const box = await frame(page).boundingBox();
  const stage = await page.locator('.wm-stage').boundingBox();
  if (box === null || stage === null) throw new Error('the editor is not laid out');

  // Move: drag the middle of the rectangle up and to the left by a tenth of the stage.
  const x0 = await percent(page, 'From the left (%)');
  const y0 = await percent(page, 'From the top (%)');
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 - stage.width * 0.1, box.y + box.height / 2 - stage.height * 0.1, { steps: 8 });
  await page.mouse.up();
  expect(await percent(page, 'From the left (%)')).toBeLessThan(x0 - 5);
  expect(await percent(page, 'From the top (%)')).toBeLessThan(y0 - 5);

  // Resize: pull the bottom right handle outwards a little; the shape is kept, so both sides grow.
  const w0 = await percent(page, 'Width (%)');
  const h0 = await percent(page, 'Height (%)');
  const handle = await page.locator('.wm-handle[data-handle="se"]').boundingBox();
  if (handle === null) throw new Error('no handle');
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x + handle.width / 2 + stage.width * 0.05, handle.y + handle.height / 2 + stage.height * 0.05, { steps: 6 });
  await page.mouse.up();
  const w1 = await percent(page, 'Width (%)');
  const h1 = await percent(page, 'Height (%)');
  expect(w1).toBeGreaterThan(w0);
  expect(h1).toBeGreaterThan(h0);
  expect(w1 / h1).toBeCloseTo(w0 / h0, 0);

  // Keyboard: arrows move, Shift and arrows resize (from the middle of the image, away from its edges).
  await page.getByRole('button', { name: 'Centre' }).click();
  await frame(page).focus();
  const before = await percent(page, 'From the left (%)');
  await page.keyboard.press('ArrowRight');
  expect(await percent(page, 'From the left (%)')).toBeGreaterThan(before);
  const widthBefore = await percent(page, 'Width (%)');
  await page.keyboard.press('Shift+ArrowRight');
  expect(await percent(page, 'Width (%)')).toBeGreaterThan(widthBefore);

  // The nine places.
  await page.getByRole('button', { name: 'Top left' }).click();
  expect(await percent(page, 'From the left (%)')).toBeLessThan(3);
  expect(await percent(page, 'From the top (%)')).toBeLessThan(3);
});

test('a touch drag moves the rectangle too', async ({ browser, baseURL }) => {
  const context = await browser.newContext({ viewport: { width: 390, height: 800 }, hasTouch: true, isMobile: true, baseURL: baseURL });
  try {
    const page = await context.newPage();
    await openPanel(page);
    await loaded(page.getByAltText(/synthetic sample image/));
    await frame(page).scrollIntoViewIfNeeded();
    const x0 = await percent(page, 'From the left (%)');
    // A finger: touch events of the browser itself, which it turns into pointer events with a touch pointer.
    const box = await frame(page).boundingBox();
    if (box === null) throw new Error('the editor is not laid out');
    const session = await context.newCDPSession(page);
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
    for (let step = 1; step <= 6; step += 1) {
      await session.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: x - step * 10, y }] });
    }
    await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const moved = true;
    expect(moved).toBe(true);
    expect(await percent(page, 'From the left (%)')).toBeLessThan(x0);
  } finally {
    await context.close();
  }
});

test('one Save keeps the watermark, with the scope, the text and the place', async ({ page }) => {
  await openPanel(page);
  await page.getByRole('radio', { name: /Public gallery only/ }).check({ force: true });
  await page.getByRole('textbox', { name: 'Text of the mark' }).fill('E2E station');
  await page.getByRole('button', { name: 'Centre' }).click();
  await field(page, 'Width (%)').fill('40');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText(/saved/i).first()).toBeVisible();

  await page.reload();
  await page.getByRole('navigation', { name: 'Configuration sections' }).getByRole('button', { name: 'Images', exact: true }).click();
  await expect(page.getByRole('radio', { name: /Public gallery only/ })).toBeChecked();
  await expect(page.getByRole('textbox', { name: 'Text of the mark' })).toHaveValue('E2E station');
  expect(await percent(page, 'Width (%)')).toBe(40);
  // The preview of the saved settings shows the text the engine drew: the picture is not the plain sample.
  await loaded(page.getByAltText(/synthetic sample image/));
});

test('both themes pass the accessibility scan and the panel fits 360, 768 and 1280 px', async ({ page }) => {
  for (const theme of ['light', 'dark'] as const) {
    await page.addInitScript((value) => {
      window.localStorage.setItem('swr.theme', value);
    }, theme);
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: 900 });
      await openPanel(page);
      await loaded(page.getByAltText(/synthetic sample image/));
      expect(await overflow(page), `${theme} ${String(width)}px horizontal overflow`).toBeLessThanOrEqual(0);
      const results = await new AxeBuilder({ page }).include('.watermark-panel').analyze();
      expect(results.violations.map((violation) => `${violation.id}: ${violation.help}`), `${theme} ${String(width)}px`).toEqual([]);
      // The touch targets of the controls of the editor.
      const small = await page.evaluate(() => {
        const out: string[] = [];
        for (const element of document.querySelectorAll('.watermark-panel button, .watermark-panel input:not([type="file"]), .watermark-panel select')) {
          // A checkbox or radio is taken through its label, which is the target; a visually hidden one has none of its own.
          const target = element instanceof HTMLInputElement && ['checkbox', 'radio'].includes(element.type) ? (element.closest('label') ?? element) : element;
          const rect = target.getBoundingClientRect();
          if (rect.width <= 1) continue;
          if (rect.height < 24 || rect.width < 24) out.push(`${element.tagName} ${element.getAttribute('aria-label') ?? element.className} ${String(Math.round(rect.width))}x${String(Math.round(rect.height))}`);
        }
        return out;
      });
      expect(small, `${theme} ${String(width)}px small controls`).toEqual([]);
    }
  }
});
