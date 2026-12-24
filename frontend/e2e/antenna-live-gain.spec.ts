// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

// Live gain, AGC and Bias-T while a pipeline receives (task 262, ADR-029), against the real binary:
// a GOES HRIT instance receives from the simulated receiver (demonstration data: it decodes nothing),
// the field mode changes the gain, the AGC and the Bias-T under it, the instance keeps running with no
// sample lost, the frequency stays refused, and Reception Quality lists the changes of the reception.
const DEVICE = 'simulated:sn:SIM-demo';
const PATH = `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}`;

test.use({
  serverConfig: {
    schemaVersion: 1,
    sdr: {
      simulatedDevicesEnabled: true,
      devices: {
        [DEVICE]: {
          connectAtStartup: true,
          settings: {
            frequencyHz: 1_694_100_000,
            sampleRate: 2_000_000,
            bandwidthHz: null,
            gain: { mode: 'overall', db: 20 },
            agc: null,
            format: 'cf32',
            deviceSettings: {},
          },
        },
      },
    },
    pipelines: {
      instances: {
        live: { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { device: DEVICE }, satellite: 'goes-19', autostart: false },
      },
    },
  },
  viewport: { width: 360, height: 740 },
  hasTouch: true,
  isMobile: true,
});

/** A request of the page itself, so that it carries the origin of the interface like any other. */
async function call(page: Page, method: string, path: string, body?: unknown): Promise<{ status: number; json: unknown }> {
  return page.evaluate(
    async ({ method, path, body }) => {
      const response = await fetch(path, {
        method,
        headers: { 'content-type': 'application/json' },
        ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      });
      const text = await response.text();
      return { status: response.status, json: text === '' ? null : (JSON.parse(text) as unknown) };
    },
    { method, path, body },
  );
}

/** Switches a switch the way a person does, by its label (the native checkbox sits under the drawn knob). */
async function toggle(page: Page, name: string): Promise<void> {
  await page.locator('label.switch', { has: page.getByRole('switch', { name }) }).click();
}

interface Status {
  readonly settings: { readonly gain: unknown; readonly agc: { readonly mode: string | null }; readonly frequencyHz: number } | null;
  readonly biasTee: { readonly enabled: boolean | null };
  readonly stream: { readonly samplesLost: number; readonly discontinuities: number; readonly interruptions: number; readonly blocks: number };
}

async function status(page: Page): Promise<Status> {
  return (await call(page, 'GET', `${PATH}/status`)).json as Status;
}

async function pipelineState(page: Page): Promise<string> {
  const { json } = await call(page, 'GET', '/api/v1/pipelines/live');
  return (json as { state: { name: string } }).state.name;
}

test.describe('Live receiver settings while a pipeline receives', () => {
  test.describe.configure({ mode: 'serial' });

  test('changes the gain, the AGC and the Bias-T under the running pipeline, which keeps receiving, and records them', async ({ page }) => {
    await page.goto('/antenna-alignment');
    expect((await call(page, 'POST', '/api/v1/pipelines/live/start')).status).toBe(200);
    // The device is held by the pipeline, which lets the three live settings change.
    await expect
      .poll(async () => {
        const { json } = await call(page, 'GET', PATH);
        return (json as { device: { availability: { owner: { liveSettings?: string[] } | null } } }).device.availability.owner?.liveSettings ?? null;
      }, { timeout: 30_000 })
      .toEqual(['gain', 'agc', 'biasTee']);
    await expect.poll(() => pipelineState(page), { timeout: 30_000 }).toMatch(/Running|Warning/);
    const before = await status(page);

    await page.reload();
    await page.getByRole('tab', { name: 'Signal' }).click();
    await page.getByRole('button', { name: 'Field mode' }).click();
    await expect(page.getByTestId('gain-value')).toHaveText('20 dB', { timeout: 15_000 });
    await expect(page.getByTestId('gain-message')).toContainText('Applies to the running reception of live');

    // The gain, live.
    for (let press = 1; press <= 4; press += 1) {
      await page.getByRole('button', { name: 'Increase gain' }).click();
      await expect(page.getByTestId('gain-value')).toHaveText(`${String(20 + press * 0.5)} dB`);
    }
    expect((await status(page)).settings?.gain).toEqual({ overallDb: 22 });

    // The switches are in the options sheet of the full-screen view; it stays open for the rest of the test.
    await page.getByTestId('field-options').click();
    await expect(page.getByRole('dialog', { name: 'Options' })).toBeVisible();

    // The AGC on, then off: the gain buttons lock while it is on.
    await toggle(page, 'Automatic gain control (AGC)');
    await expect(page.getByRole('switch', { name: 'Automatic gain control (AGC)' })).toBeChecked();
    await expect(page.getByTestId('gain-message')).toContainText('automatic gain control is on');
    await toggle(page, 'Automatic gain control (AGC)');
    await expect(page.getByRole('switch', { name: 'Automatic gain control (AGC)' })).not.toBeChecked();

    // The Bias-T, after the confirmation, then off again.
    await toggle(page, 'Bias-T (power to the antenna LNA)');
    await page.getByRole('button', { name: 'Switch it on' }).click();
    await expect(page.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' })).toBeChecked();
    expect((await status(page)).biasTee.enabled).toBe(true);
    await toggle(page, 'Bias-T (power to the antenna LNA)');
    await expect(page.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' })).not.toBeChecked();

    // The page fits the phone width in both themes and has no accessibility violations.
    for (const theme of ['light', 'dark'] as const) {
      await page.evaluate((value) => {
        document.documentElement.dataset.theme = value;
      }, theme);
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.screen.width);
      expect(overflow, `horizontal scroll, ${theme}`).toBeLessThanOrEqual(0);
      const violations = (await new AxeBuilder({ page }).analyze()).violations;
      expect(violations.map((violation) => violation.id), theme).toEqual([]);
    }

    // What the pipeline was built for stays refused, naming it.
    const refused = await call(page, 'PUT', `${PATH}/settings`, { frequencyHz: 1_694_200_000, gain: { overallDb: 10 } });
    expect(refused.status).toBe(409);
    expect(JSON.stringify(refused.json)).toContain('`live`');

    // The reception kept running, tuned as it was, with nothing lost.
    await expect.poll(async () => (await status(page)).stream.blocks, { timeout: 15_000 }).toBeGreaterThan(before.stream.blocks + 50);
    const after = await status(page);
    expect(after.settings?.frequencyHz).toBe(1_694_100_000);
    expect(after.stream.samplesLost).toBe(before.stream.samplesLost);
    expect(after.stream.discontinuities).toBe(before.stream.discontinuities);
    expect(after.stream.interruptions).toBe(before.stream.interruptions);
    expect(await pipelineState(page)).toMatch(/Running|Warning/);

    // Leaving the field mode puts the gain back; the Bias-T is left as the operator left it (off).
    await page.getByRole('button', { name: 'Full page' }).click();
    await expect.poll(async () => (await status(page)).settings?.gain).toEqual({ overallDb: 20 });

    // The recorder writes the restore within its loop (200 ms): wait for it before reading the screen.
    await expect
      .poll(async () => {
        const { json } = await call(page, 'GET', '/api/v1/receptions/setting-changes');
        const items = (json as { items: { setting: string; previous: unknown; value: unknown }[] }).items;
        return items.some((item) => item.setting === 'gain' && JSON.stringify(item.value) === '{"overallDb":20}' && item.previous !== null);
      }, { timeout: 10_000 })
      .toBe(true);

    // Reception Quality lists the start values and each change of the reception.
    await page.goto('/reception-quality?range=1h');
    const card = page.getByTestId('quality-setting-changes');
    await expect(card).toContainText('at the start: 20 dB', { timeout: 30_000 });
    await expect(card).toContainText('changed from 21.5 dB to 22 dB');
    await expect(card).toContainText('changed from off to auto');
    await expect(card).toContainText('changed from off to on');
    await expect(card).toContainText('changed from 22 dB to 20 dB');

    expect((await call(page, 'POST', '/api/v1/pipelines/live/stop')).status).toBe(200);
  });
});
