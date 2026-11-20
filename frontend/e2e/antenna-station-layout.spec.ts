// SPDX-License-Identifier: GPL-3.0-or-later

import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

// The Station form on a phone (task 265), against the real binary: the fields fill the form and the buttons wrap
// inside the card without overlapping. The field mode of the Signal tab used the global classes `.field` and
// `.field-label` of the shared form component, which centred and capped every form field, and the button row did
// not wrap, so the buttons ran over each other and out of the card.
test.use({ serverConfig: { schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } }, viewport: { width: 360, height: 740 }, hasTouch: true, isMobile: true });

interface Box {
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
}

async function layout(page: Page) {
  return page.evaluate(() => {
    const box = (element: Element): Box => {
      const r = element.getBoundingClientRect();
      return { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
    };
    const form = document.querySelector('main form');
    if (form === null) throw new Error('no form');
    const card = form.closest('.card') ?? form.parentElement ?? form;
    return {
      overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
      card: box(card),
      grid: box(form.querySelector('.field')?.parentElement ?? form),
      fields: [...form.querySelectorAll('.field')].map((field) => ({ box: box(field), maxWidth: getComputedStyle(field).maxWidth })),
      buttons: [...form.querySelectorAll('.form-actions > button')].map((button) => ({ name: button.textContent.trim(), box: box(button) })),
    };
  });
}

function overlaps(a: Box, b: Box): boolean {
  return a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
}

async function expectUsable(page: Page, buttons: number) {
  const found = await layout(page);
  expect(found.overflow, 'horizontal scroll').toBeLessThanOrEqual(0);
  expect(found.fields.length).toBeGreaterThan(5);
  for (const field of found.fields) {
    expect(field.maxWidth, 'a form field is not capped').toBe('none');
    // One column on a phone: each field is as wide as the form grid.
    expect(field.box.right - field.box.left).toBeGreaterThanOrEqual(found.grid.right - found.grid.left - 1);
  }
  expect(found.buttons).toHaveLength(buttons);
  for (const [index, button] of found.buttons.entries()) {
    expect(button.box.left, `${button.name} inside the card`).toBeGreaterThanOrEqual(found.card.left);
    expect(button.box.right, `${button.name} inside the card`).toBeLessThanOrEqual(found.card.right);
    for (const other of found.buttons.slice(index + 1)) {
      expect(overlaps(button.box, other.box), `${button.name} over ${other.name}`).toBe(false);
    }
  }
}

test('the Station form fits a 360 px phone: fields as wide as the form, buttons wrapped without overlap', async ({ page }) => {
  for (const theme of ['light', 'dark'] as const) {
    await page.addInitScript((value) => {
      window.localStorage.setItem('swr.theme', value);
    }, theme);
    await page.goto('/antenna-alignment');
    await expect(page.getByRole('button', { name: 'Save station' })).toBeVisible();
    await expectUsable(page, 3);
  }

  // Registered, the form has a fourth button (remove the station).
  await page.getByLabel('Latitude').fill('-23.5');
  await page.getByLabel('Longitude').fill('-46.6');
  await page.getByRole('button', { name: 'Save station' }).click();
  await expect(page.locator('main form').first().locator('.form-actions > button')).toHaveCount(4);
  await expectUsable(page, 4);

  // The field mode keeps its own layout, centred and bounded.
  await page.getByRole('tab', { name: 'Signal' }).click();
  await page.getByRole('button', { name: 'Field mode' }).click();
  const field = page.getByTestId('field-mode');
  await expect(field).toBeVisible();
  expect(await field.evaluate((element) => getComputedStyle(element).maxWidth)).not.toBe('none');
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
});
