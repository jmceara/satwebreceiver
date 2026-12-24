// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

// The layout styles of the collection screens checked together in a real browser (task 336, ADR-038): every collection
// screen the station serves, in the four styles, in both themes, at a desktop and a phone width. In each combination the
// list, an item opened from the list and a section opened from its address have no horizontal scroll and no axe-core
// violation, the address is the same whatever the style, and one item's settings are saved against the real server.
// Administration is a collection screen too, but the test station has no administrator (its address shows the first-access
// form), so its styles are covered by the component tests (`administration.test.tsx`).
const MEGA = 1_000_000;

test.use({
  serverTag: 'layout-styles',
  serverConfig: {
    schemaVersion: 1,
    sdr: {
      simulatedDevicesEnabled: true,
      playbackFiles: {
        noise: { path: 'playback/noise.cu8', format: 'cu8', sampleRate: 2 * MEGA, frequencyHz: 1_694_100_000 },
      },
    },
    pipelines: {
      instances: {
        replay: {
          plugin: 'goes-hrit',
          pipeline: 'goes-hrit-reception',
          source: { file: 'noise' },
          satellite: 'goes-19',
          autostart: false,
        },
      },
    },
  },
});

const STYLES = ['list-detail', 'table-panel', 'item-page', 'levels'] as const;
type Style = (typeof STYLES)[number];
const THEMES = ['light', 'dark'] as const;

const VIEWPORTS = [
  { name: 'desktop 1440 x 900', size: { width: 1440, height: 900 }, touch: false },
  { name: 'phone 360 x 740', size: { width: 360, height: 740 }, touch: true },
] as const;

/** The collection screens served to an anonymous station and a section each has, by its address and its tab. */
const SCREENS = [
  { module: 'plugin-manager', title: 'Plugin Manager', section: 'capabilities', label: 'Capabilities' },
  { module: 'sdr-manager', title: 'SDR Manager', section: 'settings', label: 'Settings' },
  { module: 'satellite-manager', title: 'Satellite Manager', section: 'transmissions', label: 'Transmissions' },
  { module: 'pipeline-manager', title: 'Pipeline Manager', section: 'stages', label: 'Stages' },
] as const;

/** The control that opens the first item from the list, in each style. */
const FIRST_ITEM: Readonly<Record<Style, string>> = {
  'list-detail': '.collection-list .collection-row',
  'table-panel': '.collection-table-name',
  'item-page': '.page-row',
  levels: '[data-level="0"] .levels-row[data-item]',
};

async function settle(page: Page, style: Style): Promise<void> {
  await expect(page.locator(`[data-style="${style}"]`)).toBeVisible();
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 });
}

/** No horizontal page scroll and no automated accessibility violation, with a label that says where. */
async function audit(page: Page, label: string): Promise<void> {
  const overflow = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, inner: window.screen.width }));
  expect(overflow.scroll, `${label}: horizontal page scroll`).toBeLessThanOrEqual(overflow.inner);
  const results = await new AxeBuilder({ page }).analyze();
  expect(
    results.violations.map((violation) => `${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).join(', ')}`),
    label,
  ).toEqual([]);
}

for (const viewport of VIEWPORTS) {
  for (const theme of THEMES) {
    test.describe(`collection screens, ${viewport.name}, ${theme} theme`, () => {
      test.use({ viewport: viewport.size, hasTouch: viewport.touch, isMobile: viewport.touch });

      test.beforeEach(async ({ page }) => {
        await page.addInitScript((value) => {
          window.localStorage.setItem('swr.theme', value);
          // The Advanced mode shows every group and field, the most a screen draws.
          window.localStorage.setItem('swr.interfaceMode', 'advanced');
        }, theme);
      });

      for (const screen of SCREENS) {
        for (const style of STYLES) {
          test(`${screen.title} in the ${style} style`, async ({ page }) => {
            await page.addInitScript((value) => {
              window.localStorage.setItem('swr.layoutStyle', value);
            }, style);

            // The list: every style draws it from the same description, and the address is the screen's own.
            await page.goto(`/${screen.module}`);
            await settle(page, style);
            await expect(page.getByRole('heading', { level: 1, name: screen.title })).toBeVisible();
            await audit(page, 'list');

            // An item opened from the list is in the address.
            await page.locator(FIRST_ITEM[style]).first().click();
            await expect(page).toHaveURL(new RegExp(`/${screen.module}/[^/]+$`));
            const item = new URL(page.url()).pathname;
            await settle(page, style);
            await audit(page, 'item');

            // A section is reachable by its address, and the style keeps it.
            await page.goto(`${item}/${screen.section}`);
            await settle(page, style);
            await expect(page).toHaveURL(new RegExp(`${item}/${screen.section}$`));
            await expect(page.getByText(screen.label, { exact: true }).first()).toBeVisible();
            await audit(page, `section ${screen.section}`);
          });
        }
      }
    });
  }
}

// One item's settings saved against the real server: the Receivers settings of the simulated receiver, in each style
// and at both widths. Each run changes the wait before the first reconnection to its own value, saves it, and finds it
// again after a reload of the same address.
let counter = 0;
for (const viewport of VIEWPORTS) {
  test.describe(`saving the settings of one receiver, ${viewport.name}`, () => {
    test.use({ viewport: viewport.size, hasTouch: viewport.touch, isMobile: viewport.touch });

    for (const style of STYLES) {
      test(`in the ${style} style`, async ({ page }) => {
        counter += 1;
        const value = 1500 + counter * 100;
        await page.addInitScript(
          ({ choice }) => {
            window.localStorage.setItem('swr.layoutStyle', choice);
            window.localStorage.setItem('swr.interfaceMode', 'advanced');
          },
          { choice: style },
        );
        await page.goto('/sdr-manager');
        await settle(page, style);
        await page.locator(FIRST_ITEM[style]).first().click();
        await expect(page).toHaveURL(/\/sdr-manager\/[^/]+$/);
        const item = new URL(page.url()).pathname;
        await page.goto(`${item}/settings`);
        await settle(page, style);
        // *Levels* lists the groups of a Settings section first.
        if (style === 'levels') await page.getByRole('button', { name: /^Connection/ }).click();

        const wait = page.getByRole('textbox', { name: 'Wait before the first attempt' });
        await expect(wait).toBeVisible();
        await wait.fill(String(value));
        await expect(page.getByText('1 unsaved change')).toBeVisible();
        await page.getByRole('button', { name: 'Save', exact: true }).click();
        // A change that touches the reception asks first: the save is confirmed, or it is already done.
        const dialog = page.getByRole('dialog', { name: 'Change an option that affects the reception?' });
        const saved = page.getByText('No unsaved changes');
        await expect(dialog.or(saved)).toBeVisible();
        if (await dialog.isVisible()) await dialog.getByRole('button').last().click();
        await expect(page.getByText('No unsaved changes')).toBeVisible();

        await page.reload();
        await settle(page, style);
        if (style === 'levels') await page.getByRole('button', { name: /^Connection/ }).click();
        await expect(page.getByRole('textbox', { name: 'Wait before the first attempt' })).toHaveValue(new RegExp(`^${String(value).replace(/(\d)(\d{3})$/, '$1,?$2')}$`));
        expect(new URL(page.url()).pathname).toBe(`${item}/settings`);
      });
    }
  });
}
