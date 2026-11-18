// SPDX-License-Identifier: GPL-3.0-or-later

import { randomBytes } from 'node:crypto';

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';

/**
 * Reception Quality served by the real binary (task 227): a pipeline instance plays back an IQ file
 * (noise: it decodes to nothing, but the monitor publishes the reception and pipeline measurements),
 * the Live range follows the `monitor.snapshot` channel and the chart is drawn by uPlot on a canvas.
 * Nothing is mocked.
 */
const MEGA = 1_000_000;

test.use({
  serverConfig: {
    schemaVersion: 1,
    sdr: {
      devices: {
        'file:sn:noise': {
          settings: {
            frequencyHz: 1_694_100_000,
            sampleRate: 2 * MEGA,
            bandwidthHz: null,
            gain: { mode: 'stages', stages: [] },
            agc: null,
            format: 'cu8',
            deviceSettings: {},
          },
        },
      },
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
          autostart: true,
        },
      },
    },
  },
  serverFiles: { 'playback/noise.cu8': randomBytes(2 * 2 * MEGA * 120) },
});

test.describe('Reception Quality served by the real binary', () => {
  test('draws a live chart with points while the reference playback runs and says what is not published', async ({ page }) => {
    await page.goto('/reception-quality');
    await expect(page.getByRole('heading', { level: 1, name: 'Reception Quality' })).toBeVisible();
    await expect(page.getByRole('tab', { name: 'Live', selected: true })).toBeVisible();

    // At least one chart receives points from the monitor channel and is painted by uPlot.
    const drawn = page.locator('.ts-chart[data-points]:not([data-points="0"])');
    await expect(drawn.first()).toBeVisible({ timeout: 25_000 });
    await expect(drawn.first().locator('canvas')).toBeVisible();
    await expect(drawn.first().locator('.u-legend')).toBeVisible();

    // The figures the station does not publish are shown as such, with no chart.
    await expect(page.getByText('Not Implemented')).toHaveCount(2);
    await expect(page.getByText(/does not expose the lock state/)).toBeVisible();
  });

  test('switches the range, keeps it in the address and has no horizontal overflow at 360 px', async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 780 });
    await page.goto('/reception-quality');
    await expect(page.getByRole('heading', { level: 1, name: 'Reception Quality' })).toBeVisible();
    await page.getByRole('tab', { name: '1 hour' }).click();
    await expect(page).toHaveURL(/range=1h/);
    await expect(page.getByText(/Each point summarizes \d+ minutes? of the history\./)).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
  });

  for (const theme of ['light', 'dark'] as const) {
    test(`has no accessibility violations in the ${theme} theme`, async ({ page }) => {
      await page.addInitScript((value) => {
        window.localStorage.setItem('swr.theme', value);
      }, theme);
      await page.goto('/reception-quality');
      await expect(page.getByRole('heading', { level: 1, name: 'Reception Quality' })).toBeVisible();
      await expect(page.getByRole('heading', { level: 2, name: 'Carrier frequency offset' })).toBeVisible();
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations).toEqual([]);
    });
  }
});
