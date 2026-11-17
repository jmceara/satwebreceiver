// SPDX-License-Identifier: GPL-3.0-or-later

import { randomBytes } from 'node:crypto';

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';

/**
 * Reception History served by the real binary (task 170): a pipeline instance plays back an IQ file
 * (noise: it decodes to nothing), the history records the run, the list follows it while it runs and
 * the detail shows the statistics as the pipeline counted them. Nothing is mocked.
 */
const MEGA = 1_000_000;

test.use({
  serverConfig: {
    schemaVersion: 1,
    sdr: {
      // The IQ file is a device of the file source, tuned to the recording; the instance connects it.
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
          autostart: false,
        },
      },
    },
  },
  // 60 s of noise at 2 MS/s: long enough to look at the run while it runs.
  serverFiles: { 'playback/noise.cu8': randomBytes(2 * 2 * MEGA * 60) },
});

test.describe.configure({ mode: 'serial' });

test.describe('Reception History served by the real binary', () => {
  test('says nothing was recorded when no reception ran', async ({ page }) => {
    await page.goto('/reception-history');
    await expect(page.getByRole('heading', { level: 1, name: 'Reception History' })).toBeVisible();
    await expect(page.getByText('No receptions recorded yet')).toBeVisible();
    await expect(page.getByRole('table')).toHaveCount(0);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });

  test('records a playback run, shows it in progress and then stopped, with its statistics', async ({
    page,
    request,
    server,
  }) => {
    const started = await request.post('/api/v1/pipelines/replay/start', { headers: { Origin: server.url } });
    expect(started.status(), await started.text()).toBe(200);

    await page.goto('/reception-history');
    const rows = page.getByRole('table', { name: 'Receptions' }).getByRole('row');
    await expect(rows).toHaveCount(2);
    const row = rows.nth(1);
    await expect(row).toContainText('In progress');
    await expect(row).toContainText('Playback');
    await expect(row).toContainText('goes-19');
    await expect(row.locator('time').first()).toContainText('UTC');
    // The duration of a reception in progress runs on the page.
    const duration = row.locator('td').nth(1);
    const before = await duration.innerText();
    await expect.poll(async () => duration.innerText(), { timeout: 10_000 }).not.toBe(before);
    expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);

    const stopped = await request.post('/api/v1/pipelines/replay/stop', { headers: { Origin: server.url } });
    expect(stopped.status(), await stopped.text()).toBe(200);
    // The list follows the channel without a reload.
    await expect(row).toContainText('Stopped', { timeout: 15_000 });
    await expect(row).not.toContainText('In progress');

    // The detail: configuration, statistics as tiles, the products.
    await row.getByRole('link').click();
    await expect(page).toHaveURL(/id=r/);
    await expect(page.getByRole('heading', { level: 1, name: 'Reception of goes-19' })).toBeVisible();
    await expect(page.getByText('IQ file playback')).toBeVisible();
    await expect(page.getByText('file:sn:noise')).toBeVisible();
    await expect(page.getByText('Packets received', { exact: true })).toBeVisible();
    await expect(page.getByText('This reception produced no product.')).toBeVisible();
    expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);

    // The same page in the dark theme has no accessibility violation either (contrast included).
    await page.emulateMedia({ colorScheme: 'dark' });
    expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
    await page.emulateMedia({ colorScheme: 'light' });

    // The API says the same as the screen: one reception, ended as stopped, the statistics real.
    const list = (await (await request.get('/api/v1/receptions')).json()) as {
      total: number;
      items: { id: string; endReason: string; source: { playback: boolean }; statistics: { packetsReceived: number | null } }[];
    };
    expect(list.total).toBe(1);
    expect(list.items[0]?.endReason).toBe('stopped');
    expect(list.items[0]?.source.playback).toBe(true);

    // Back to the list keeps the view; a filter that matches nothing says so.
    await page.getByRole('link', { name: 'Back to the history' }).click();
    await expect(page.getByRole('table', { name: 'Receptions' })).toBeVisible();
    await page.getByLabel('How it ended').selectOption('error');
    await expect(page.getByText('No reception matches the filters')).toBeVisible();
    await expect(page).toHaveURL(/end=error/);
  });

  test('is usable in Brazilian Portuguese and on a phone without horizontal scroll', async ({ page }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('swr.language', 'pt-BR');
    });
    await page.setViewportSize({ width: 360, height: 800 });
    await page.goto('/reception-history');
    await expect(page.getByRole('heading', { level: 1, name: 'Reception History' })).toBeVisible();
    await expect(page.getByRole('table', { name: 'Recepções' })).toBeVisible();
    await expect(page.getByRole('table').getByText('Parada')).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
  });
});
