// SPDX-License-Identifier: GPL-3.0-or-later

import type { APIRequestContext, Page } from '@playwright/test';

import { MODULES } from '../src/app/modules';
import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';
import { writeFixtureStore, writeOrganizedStore } from './support/store';

/**
 * Every screen on a small phone draws nothing over another text and nothing past the side of the screen (task 447):
 * both interface modes and both languages (Portuguese words are longer), on a station that has something to show: a
 * receiver that runs, markers on the spectrum, images, the colour rules switched on and a registered place.
 */
test.use({
  serverTag: 'phone-layout',
  serverConfig: {
    schemaVersion: 1,
    sdr: { simulatedDevicesEnabled: true },
    images: { enhancedProducts: true },
    antenna: { station: { latitude: -23.55, longitude: -46.63 }, pointing: { target: 'goes-19' } },
    // One station serves every screen of this file, a new browser each: far more files than a person asks for in a minute.
    security: { rateLimitReadPerMinute: 12_000 },
  },
});
test.use({ viewport: { width: 360, height: 740 }, hasTouch: true, isMobile: true });
test.describe.configure({ timeout: 60_000 });

const TABS = ['antenna', 'satellite', 'orbit', 'pointing', 'passes', 'phone', 'signal', 'assistant'];
const SECTIONS = ['reception', 'interface', 'network', 'sdr', 'processing', 'storage', 'images', 'monitoring', 'logging', 'security', 'orbit'];

/** The Simple mode in its own frame (task 439); the Advanced mode does not have them. */
const SIMPLE_SCREENS = ['/simple', '/simple/antenna', '/simple/antenna/align', '/simple/antenna/phone', '/simple/first-picture', '/simple/settings'];

const routes = [
  ...MODULES.map((module) => module.path),
  ...TABS.map((tab) => `/antenna-alignment/${tab}`),
  ...SECTIONS.map((section) => `/configuration?section=${section}`),
];

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

async function open(page: Page, route: string): Promise<void> {
  await page.goto(route);
  await expect(page.locator('main#main-content')).toBeVisible();
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
}

/** The problems of the screen, and of the first item and the first page of it on a screen that opens in levels. */
async function problemsOf(page: Page, route: string): Promise<string[]> {
  await open(page, route);
  const found = await layoutProblems(page);
  const row = page.locator('[data-level="0"] .levels-row').first();
  if ((await row.count()) === 0) return found;
  await row.click();
  await expect(page.locator('[data-level="1"]')).toBeVisible();
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
  found.push(...(await layoutProblems(page)).map((problem) => `first item: ${problem}`));
  const more = page.locator('[aria-labelledby="levels-more"] .levels-row').first();
  if ((await more.count()) === 0) return found;
  await more.click();
  await expect(page.locator('[data-level="2"]')).toBeVisible();
  found.push(...(await layoutProblems(page)).map((problem) => `first page of the item: ${problem}`));
  return found;
}

/** A server lives as long as its worker, and a failed test starts another: the station is prepared once in each. */
let prepared = false;
test.beforeEach(async ({ browser, request, server }) => {
  if (prepared) return;
  writeFixtureStore(server.dataDir);
  writeOrganizedStore(server.dataDir);
  await reindex(request, server.url);
  const page = await browser.newPage({ baseURL: server.url });
  await page.goto('/spectrum-analyzer');
  await page.getByRole('button', { name: 'Connect' }).click();
  await page.getByRole('button', { name: 'Start' }).click();
  await expect(page.locator('.spectrum-readout')).toContainText('Live');
  await page.close();
  prepared = true;
});

for (const mode of ['simple', 'advanced']) {
  for (const language of ['en', 'pt-BR']) {
    test.describe(`${mode}, ${language}`, () => {
      for (const route of mode === 'simple' ? [...routes, ...SIMPLE_SCREENS] : routes) {
        test(`${route} has no text over another and nothing past the side`, async ({ page }) => {
          await page.addInitScript(
            ([chosenMode, chosenLanguage]) => {
              window.localStorage.setItem('swr.interfaceMode', chosenMode ?? '');
              window.localStorage.setItem('swr.language', chosenLanguage ?? '');
              window.localStorage.setItem(
                'swr.spectrum.markers',
                JSON.stringify([
                  { id: 'A', frequencyHz: 138_359_148 },
                  { id: 'B', frequencyHz: 137_892_742 },
                ]),
              );
            },
            [mode, language],
          );
          expect(await problemsOf(page, route)).toEqual([]);
        });
      }
    });
  }
}

/** The notice is wholly on the screen, over everything else and above the bar at the bottom. */
async function noticeInSight(page: Page, role: 'success' | 'error'): Promise<string> {
  const notice = page.locator(`.toast.${role}`);
  await expect(notice).toBeVisible();
  const [box, bar] = await Promise.all([notice.boundingBox(), page.locator('.menu-tabs').boundingBox()]);
  expect(box?.y ?? -1).toBeGreaterThanOrEqual(0);
  expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(bar?.y ?? 0);
  return (await notice.textContent()) ?? '';
}

test('Save of the Images answers where it was pressed: the reason with the field in sight, then the success', async ({ page }) => {
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
    window.localStorage.setItem('swr.language', 'en');
  });
  await open(page, '/configuration?section=images');
  const days = page.getByRole('textbox', { name: /Days of images shown/ });
  const save = page.getByRole('button', { name: 'Save', exact: true });
  await days.fill('999');
  await save.click();
  expect(await noticeInSight(page, 'error')).toContain('Not saved.');
  await expect(days).toBeInViewport();
  await expect(days).toBeFocused();
  await page.getByRole('button', { name: 'Dismiss' }).click();
  // Every product of the gallery together, more than the 32 of before.
  await days.fill('7');
  const all = page.getByRole('button', { name: /^Select all/ });
  for (let group = 0; group < (await all.count()); group += 1) if (await all.nth(group).isEnabled()) await all.nth(group).click();
  expect(await page.locator('.public-gallery-panel input[type="checkbox"]:checked, .kind-option input:checked').count()).toBeGreaterThan(32);
  await save.click();
  expect(await noticeInSight(page, 'success')).toContain('Configuration saved.');
});
