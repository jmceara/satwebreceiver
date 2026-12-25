// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

// The simulated receiver has a tone at 137.125 MHz (docs/modules/swr-sdr-hal.md#simulated-driver); its data is
// demonstration data. The assistant walks the eight steps against the real binary: its place is kept by the station
// (it survives a reload), the pre-checks read the receiver, the positions recorded in step 6 are ranked in step 7 by
// the spectrum reading the server took, and the summary of step 8 is written to the alignment log.
const DEVICE = 'simulated:sn:SIM-demo';

test.use({
  // The assistant is a tab of the Advanced mode since task 448.
  fullInterface: true,
  serverConfig: {
    schemaVersion: 1,
    sdr: { simulatedDevicesEnabled: true },
    antenna: { station: { latitude: -22.9068, longitude: -43.1729 }, pointing: { target: 'goes-19' } },
  },
});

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

test.describe('Antenna alignment assistant on the simulated receiver', () => {
  test.describe.configure({ mode: 'serial' });

  test('walks the eight steps, keeps its place across a reload and saves the summary to the log', async ({ page }) => {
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
    await page.getByRole('tab', { name: 'Alignment assistant' }).click();

    // 1. The satellite.
    await page.getByRole('button', { name: 'Start the assistant' }).click();
    await expect(page.getByText('Step 1 of 8')).toBeVisible();
    await page.getByRole('tabpanel', { name: 'Alignment assistant' }).getByLabel('Satellite', { exact: true }).selectOption('goes-19');
    await page.getByRole('button', { name: 'Next' }).click();

    // 2. The location is registered; the assistant never shows it.
    await expect(page.getByTestId('check-station')).toContainText('A location is registered');
    await expect(page.getByRole('tabpanel', { name: 'Alignment assistant' })).not.toContainText('22.9068');
    await page.getByRole('button', { name: 'Next' }).click();

    // 3. The pointing is calculated and the checks say whether it can be used.
    await expect(page.getByTestId('check-visible')).toHaveAttribute('data-state', 'ok');
    await expect(page.getByTestId('check-orbital')).toHaveAttribute('data-state', /info|ok|warning/);
    await page.getByRole('button', { name: 'Next' }).click();

    // 4. The angles: the pointing page for the chosen satellite.
    await expect(page.getByTestId('pointing-result')).toBeVisible();
    await page.getByRole('button', { name: 'Next' }).click();

    // 5. The signal: the receiver is open and tuned, the Bias-T state and its note are shown, and nothing is switched.
    await expect(page.getByTestId('check-receiver')).toHaveAttribute('data-state', 'ok');
    await expect(page.getByTestId('check-biasTee')).toBeVisible();
    await expect(page.getByTestId('bias-note')).toContainText('never changes it');
    await page.getByLabel('Center frequency (MHz)').fill('137.125');
    await page.getByRole('button', { name: 'Measure this band' }).click();
    await expect(page.getByTestId('alignment-snr')).toHaveText(/-?\d+(\.\d+)? dB/, { timeout: 15_000 });
    await page.getByRole('button', { name: 'Next' }).click();

    // The place is kept by the station: a reload resumes at step 6 with the satellite chosen.
    await page.reload();
    await page.getByRole('tab', { name: 'Alignment assistant' }).click();
    await expect(page.getByText('Step 6 of 8')).toBeVisible();

    // 6. Two positions are recorded with the satellite filled in.
    await page.getByRole('button', { name: 'Record a reading' }).click();
    await expect(page.getByLabel('Satellite (optional)')).toHaveValue('goes-19');
    await page.getByLabel('Azimuth').fill('231.5');
    await page.getByLabel('Elevation').fill('41');
    await page.getByRole('button', { name: 'Record this reading' }).click();
    await expect(page.getByRole('table', { name: 'Alignment log' })).toBeVisible();
    await page.getByRole('button', { name: 'Record a reading' }).click();
    await page.getByLabel('Azimuth').fill('233');
    await page.getByRole('button', { name: 'Record this reading' }).click();
    await expect(page.getByRole('table', { name: 'Alignment log' }).getByRole('row')).toHaveCount(3);
    await page.getByRole('button', { name: 'Next' }).click();

    // 7. Both are compared, each with a quality from the reading the server took.
    const results = page.getByTestId('results-table').getByRole('row');
    await expect(results).toHaveCount(3);
    await expect(results.nth(1)).toContainText(/\d+ %/);
    await page.getByRole('button', { name: 'Next' }).click();

    // 8. The best alignment, then the summary is saved and the session ends.
    await expect(page.getByTestId('best-alignment')).toBeVisible();
    const violations = (await new AxeBuilder({ page }).analyze()).violations;
    expect(violations.map((violation) => violation.id)).toEqual([]);
    await page.getByRole('button', { name: 'Save the summary and finish' }).click();
    await expect(page.getByRole('heading', { name: 'Alignment finished' })).toBeVisible();

    // The finished session is kept too, and the summary is an entry of the log.
    await page.reload();
    await page.getByRole('tab', { name: 'Alignment assistant' }).click();
    await expect(page.getByRole('heading', { name: 'Alignment finished' })).toBeVisible();
    await page.getByRole('tab', { name: 'Signal' }).click();
    await expect(page.getByRole('table', { name: 'Alignment log' })).toContainText('[assistant]');

    // A new alignment starts afresh.
    await page.getByRole('tab', { name: 'Alignment assistant' }).click();
    await page.getByRole('button', { name: 'Start a new alignment' }).click();
    await expect(page.getByRole('button', { name: 'Start the assistant' })).toBeVisible();

    // Leaves the receiver as it found it.
    expect(await call(page, 'DELETE', `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}/signal-quality`)).toBe(200);
    expect(await call(page, 'POST', `/api/v1/sdr/devices/${encodeURIComponent(DEVICE)}/disconnect`)).toBe(200);
  });
});
