// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext, Page } from '@playwright/test';

import { DASHBOARD_STYLES, MENU_VARIANTS } from '../src/shared/preferences/model';
import { expect, startAdvanced, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';
import { reindex, scanTime } from './support/publicGallery';
import { writeScanProduct } from './support/store';

/**
 * Every dashboard style in every menu, at the three sizes and in both themes (task 417), on a station that has something to show: a
 * reception that runs on the simulated receiver and images. Nothing scrolls sideways, no text stands over another or past the side,
 * no widget fails, and the accessibility scan has no finding.
 */
const DEVICE = 'simulated:sn:SIM-demo';
test.use({
  serverTag: 'dashboard-matrix',
  serverConfig: {
    schemaVersion: 1,
    sdr: {
      simulatedDevicesEnabled: true,
      devices: {
        [DEVICE]: {
          connectAtStartup: true,
          settings: { frequencyHz: 1_694_100_000, sampleRate: 2_000_000, bandwidthHz: null, gain: { mode: 'overall', db: 20 }, agc: null, format: 'cf32', deviceSettings: {} },
        },
      },
    },
    pipelines: {
      instances: {
        live: { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { device: DEVICE }, satellite: 'goes-19', autostart: false },
      },
    },
  },
});

/** Makes a style and a menu the default of the station: a browser that has not chosen any follows it. */
async function choose(request: APIRequestContext, origin: string, dashboardStyle: string, menuVariant: string) {
  const { settings, revision } = (await (await request.get('/api/v1/config')).json()) as { settings: { interface: Record<string, unknown> }; revision: string };
  const saved = await request.put('/api/v1/config/sections/interface', {
    headers: { Origin: origin, 'If-Match': `"${revision}"` },
    data: { ...settings.interface, dashboardStyle, menuVariant },
  });
  expect(saved.ok(), await saved.text()).toBe(true);
}

/** What only one style draws. */
const MARK: Readonly<Record<(typeof DASHBOARD_STYLES)[number], string>> = {
  'widgets-story': '[data-widget-id="story"]',
  'clean-analytics': '.health-header, [aria-label="Station health"]',
  'mission-control': '.mission-bar',
  'signal-chain': '[data-widget-id="chain"]',
};

async function check(page: Page, what: string) {
  await expect(page.locator('.widget-grid').last()).toBeVisible();
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 20_000 });
  await expect(page.getByText('This widget stopped working')).toHaveCount(0);
  expect.soft(await layoutProblems(page), what).toEqual([]);
  for (const theme of ['light', 'dark']) {
    await page.evaluate((value) => {
      document.documentElement.dataset['theme'] = value;
    }, theme);
    await page.waitForTimeout(500);
    expect.soft(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), `${what}, ${theme}: sideways scroll`).toBeLessThanOrEqual(0);
    const { violations } = await new AxeBuilder({ page }).analyze();
    expect.soft(violations.map(({ id, nodes }) => `${id}: ${nodes.map((node) => node.target.join(' ')).slice(0, 3).join(' | ')}`), `${what}, ${theme}`).toEqual([]);
  }
}

/** A server lives as long as its worker, and a failed test starts another: the station is prepared once in each. */
let prepared = false;
test.beforeEach(async ({ request, server }) => {
  if (prepared) return;
  for (let index = 0; index < 3; index += 1) writeScanProduct(server.dataDir, { name: `matrix-${String(index)}.png`, channel: '13', time: scanTime(index), width: 320, height: 320, seed: 1 + index });
  await reindex(request, server);
  expect((await request.post('/api/v1/pipelines/live/start', { headers: { Origin: server.url } })).status()).toBe(200);
  await expect.poll(async () => await (await request.get('/api/v1/pipelines')).text(), { timeout: 20_000 }).toContain('"name":"Running"');
  prepared = true;
});

for (const style of DASHBOARD_STYLES)
  for (const [name, width, height, touch] of [
    ['a computer', 1440, 900, false],
    ['a tablet', 820, 1180, true],
    ['a phone', 390, 844, true],
  ] as const)
    test(`${style} on ${name} in every menu`, async ({ browser, request, server }, testInfo) => {
      test.setTimeout(240_000);
      for (const variant of MENU_VARIANTS) {
        await choose(request, server.url, style, variant);
        const context = await browser.newContext({ baseURL: server.url, viewport: { width, height }, hasTouch: touch, isMobile: touch && width < 768 });
        await startAdvanced(context);
        const page = await context.newPage();
        await page.goto('/');
        await expect(page.locator(MARK[style]).first()).toBeVisible();
        await check(page, `${style}, ${name}, menu ${variant}`);
        await page.screenshot({ path: testInfo.outputPath(`${style}-${variant}-${String(width)}.png`), fullPage: true });
        if (style === 'clean-analytics' && variant === 'story')
          for (const tab of ['SDR', 'Processing', 'Storage & system']) {
            await page.getByRole('tab', { name: tab }).click();
            await check(page, `${style}, ${tab}, ${name}`);
          }
        await context.close();
      }
    });
