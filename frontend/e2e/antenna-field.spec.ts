// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

// The field mode of the alignment signal (task 260) on a phone-sized screen, against the real binary
// and the simulated receiver (demonstration data): its overall gain is 0 to 45 dB in 0.5 dB steps and
// may change while it streams; the generator adds the gain to every level, so a live change moves the
// channel power the station measures (the SNR stays, tone and noise rise together).
const DEVICE = 'simulated:sn:SIM-demo';
const PATH = `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}`;

test.use({
  serverConfig: { schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } },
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

/** The channel power of the band now, dBFS, once the estimate measures. */
async function channelPower(page: Page): Promise<number> {
  let value = null as number | null;
  await expect
    .poll(
      async () => {
        const { json } = await call(page, 'GET', `/api/v1/antenna/alignment/signal?device=${encodeURIComponent(DEVICE)}`);
        const spectrum = (json as { spectrum: { state: string; channelPowerDbfs: number | null } }).spectrum;
        value = spectrum.state === 'measuring' ? spectrum.channelPowerDbfs : null;
        return value;
      },
      { timeout: 15_000 },
    )
    .not.toBeNull();
  return value ?? Number.NaN;
}

async function appliedGain(page: Page): Promise<unknown> {
  const { json } = await call(page, 'GET', `${PATH}/status`);
  return (json as { settings: { gain: unknown } | null }).settings?.gain ?? null;
}

test.describe('Field mode on the simulated receiver', () => {
  test.describe.configure({ mode: 'serial' });

  test('changes the gain live within the receiver limits, moves the signal and puts the gain back on leaving', async ({ page }) => {
    await page.goto('/antenna-alignment');
    expect((await call(page, 'POST', `${PATH}/connect`)).status).toBe(200);
    expect(
      (
        await call(page, 'PUT', `${PATH}/settings`, {
          frequencyHz: 137_500_000,
          sampleRateSps: 2_400_000,
          gain: { overallDb: 10 },
        })
      ).status,
    ).toBe(200);
    expect((await call(page, 'PUT', `${PATH}/signal-quality`, { centerHz: 137_125_000, bandwidthHz: 50_000 })).status).toBe(200);
    await page.reload();
    await page.getByRole('tab', { name: 'Signal' }).click();
    await page.getByRole('button', { name: 'Field mode' }).click();

    // A large score from the spectrum estimate, with its word and source; no decoder runs.
    await expect(page.getByTestId('field-percent')).toHaveText(/^\d+%$/, { timeout: 15_000 });
    await expect(page.getByTestId('field-source')).toContainText('spectrum estimate');
    await expect(page.getByTestId('field-viterbi')).toHaveText('—');

    // The limits are the receiver's.
    await expect(page.getByTestId('gain-value')).toHaveText('10 dB');
    await expect(page.getByTestId('gain-min')).toHaveText('min 0 dB');
    await expect(page.getByTestId('gain-max')).toHaveText('max 45 dB');
    await expect(page.getByTestId('gain-message')).toContainText('Applied live');

    const before = await channelPower(page);
    // Six presses of 0.5 dB: the value shown is the one the receiver reports.
    for (let press = 1; press <= 6; press += 1) {
      await page.getByRole('button', { name: 'Increase gain' }).click();
      await expect(page.getByTestId('gain-value')).toHaveText(`${String(10 + press * 0.5)} dB`);
    }
    expect(await appliedGain(page)).toEqual({ overallDb: 13 });
    // The simulated signal moved with the gain: the channel power rises by about 3 dB.
    await expect.poll(() => channelPower(page), { timeout: 15_000 }).toBeGreaterThan(before + 2);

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

    // The options sheet fits the phone width and has no accessibility violations either.
    await page.getByTestId('field-options').click();
    await expect(page.getByRole('dialog', { name: 'Options' })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.screen.width)).toBeLessThanOrEqual(0);
    expect((await new AxeBuilder({ page }).analyze()).violations.map((violation) => violation.id)).toEqual([]);
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();

    // Record position: the entry keeps the gain the receiver applied.
    await page.getByTestId('field-record').click();
    await expect(page.getByTestId('field-recorded')).toContainText('gain 13 dB');

    // Leaving the field mode without keeping the gain puts the configured one back.
    await expect(page.getByTestId('gain-persistence')).toContainText('Leaving this page puts back 10 dB');
    await page.getByRole('button', { name: 'Leave full screen' }).click();
    await expect.poll(() => appliedGain(page)).toEqual({ overallDb: 10 });

    // Kept: leaving no longer restores.
    await page.getByRole('button', { name: 'Field mode' }).click();
    await page.getByRole('button', { name: 'Increase gain' }).click();
    await expect(page.getByTestId('gain-value')).toHaveText('10.5 dB');
    await page.getByRole('button', { name: 'Keep this gain' }).click();
    await page.getByRole('button', { name: 'Leave full screen' }).click();
    await page.waitForTimeout(500);
    expect(await appliedGain(page)).toEqual({ overallDb: 10.5 });

    // Leaves the receiver as it found it.
    expect((await call(page, 'DELETE', `${PATH}/signal-quality`)).status).toBe(200);
    expect((await call(page, 'POST', `${PATH}/disconnect`)).status).toBe(200);
  });
});
