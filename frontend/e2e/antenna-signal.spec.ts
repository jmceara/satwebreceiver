// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

// The simulated receiver has a tone at 137.125 MHz (docs/modules/swr-sdr-hal.md#simulated-driver); its
// data is demonstration data. The page measures the band around it and the alignment log records the
// reading the station takes.
const DEVICE = 'simulated:sn:SIM-demo';

test.use({ serverConfig: { schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } } });

/** A request of the page itself, so that it carries the origin of the interface like any other. */
async function call(page: Page, method: string, path: string, body?: unknown): Promise<number> {
  return page.evaluate(
    async ({ method, path, body }) => {
      const response = await fetch(path, {
        method,
        headers: { 'content-type': 'application/json' },
        ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      });
      return response.status;
    },
    { method, path, body },
  );
}

test.describe('Antenna alignment signal on the simulated receiver', () => {
  // The tests share one server and its receiver.
  test.describe.configure({ mode: 'serial' });

  test('says the receiver is not connected before it is', async ({ page }) => {
    await page.goto('/antenna-alignment');
    await page.getByRole('tab', { name: 'Signal' }).click();
    await expect(page.getByText('The receiver is not connected')).toBeVisible();
    // No value is shown for a receiver that does not receive.
    await expect(page.getByTestId('alignment-snr')).toHaveText('—');
  });

  test('measures a band, shows the signal with its source and records and compares readings', async ({ page }) => {
    await page.goto('/antenna-alignment');
    expect(await call(page, 'POST', `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}/connect`)).toBe(200);
    expect(
      await call(page, 'PUT', `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}/settings`, {
        frequencyHz: 137_500_000,
        sampleRateSps: 2_400_000,
        gain: { overallDb: 20 },
      }),
    ).toBe(200);
    await page.reload();
    await page.getByRole('tab', { name: 'Signal' }).click();

    // Without a band the estimate says so and shows nothing.
    await expect(page.getByText(/no band is chosen/).first()).toBeVisible();
    await page.getByLabel('Center frequency (MHz)').fill('137.125');
    await page.getByRole('button', { name: 'Measure this band' }).click();

    // The estimate arrives: a number in dB, its level, and the label of where it comes from.
    const snr = page.getByTestId('alignment-snr');
    await expect(snr).toHaveText(/-?\d+(\.\d+)? dB/, { timeout: 15_000 });
    await expect(page.getByText('Calculated estimate')).toBeVisible();
    await expect(page.getByText(/Channel power: -?\d/)).toBeVisible();
    // The simulated receiver runs no decoder: the page says so instead of showing zeros.
    await expect(page.getByText(/No running pipeline publishes decoder metrics/)).toBeVisible();
    // The history chart draws once there are readings.
    await expect(page.locator('.ts-chart[data-points]:not([data-points="0"])')).toBeVisible({ timeout: 15_000 });

    // Two readings are recorded with the positions entered, and carry the spectrum reading of the server.
    await page.getByRole('button', { name: 'Record a reading' }).click();
    await page.getByLabel('Azimuth').fill('231.5');
    await page.getByLabel('Elevation').fill('41');
    await page.getByRole('button', { name: 'Record this reading' }).click();
    await expect(page.getByRole('table', { name: 'Alignment log' })).toBeVisible();
    await page.getByRole('button', { name: 'Record a reading' }).click();
    await page.getByLabel('Azimuth').fill('233');
    await page.getByRole('button', { name: 'Record this reading' }).click();
    const rows = page.getByRole('table', { name: 'Alignment log' }).getByRole('row');
    await expect(rows).toHaveCount(3);
    await expect(rows.nth(1)).toContainText('233');
    await expect(rows.nth(1)).toContainText(/-?\d+(\.\d+)? dB/);

    // They are compared: the second minus the first.
    await page.getByRole('checkbox', { name: /^Compare the reading of/ }).nth(0).check();
    await page.getByRole('checkbox', { name: /^Compare the reading of/ }).nth(1).check();
    await expect(page.getByRole('heading', { name: 'Comparison' })).toBeVisible();

    const violations = (await new AxeBuilder({ page }).analyze()).violations;
    expect(violations.map((violation) => violation.id)).toEqual([]);

    // The log is kept by the station: a reload shows it again.
    await page.reload();
    await page.getByRole('tab', { name: 'Signal' }).click();
    await expect(page.getByRole('table', { name: 'Alignment log' }).getByRole('row')).toHaveCount(3);

    // An entry is deleted after a confirmation.
    await page.getByRole('button', { name: /^Delete the reading of/ }).first().click();
    await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
    await expect(page.getByRole('table', { name: 'Alignment log' }).getByRole('row')).toHaveCount(2);

    // The tone is off by default.
    await expect(page.getByRole('switch', { name: 'Tone that follows the signal' })).not.toBeChecked();

    // Leaves the receiver as it found it.
    expect(await call(page, 'DELETE', `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}/signal-quality`)).toBe(200);
    expect(await call(page, 'POST', `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}/disconnect`)).toBe(200);
  });
});
