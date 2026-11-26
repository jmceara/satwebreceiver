// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';

// The SDR Manager drives the simulated receiver through the real application (docs/modules/swr-sdr-hal.md#simulated-driver).
// Its data is demonstration data, and the screen labels the receiver as simulated.

test.use({ serverConfig: { schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } } });

test.describe('SDR Manager on the simulated receiver', () => {
  // The tests share one server and its receiver: the first connects and configures it.
  test.describe.configure({ mode: 'serial' });

  test('connects, configures for the first time, tunes and disconnects from the browser', async ({ page }) => {
    await page.goto('/sdr-manager');
    await expect(page.getByRole('heading', { level: 1, name: 'SDR Manager' })).toBeVisible();
    await expect(page.getByText('Simulated', { exact: true })).toBeVisible();

    // A receiver that is not open offers no live controls, only the way to open it.
    await page.getByRole('tab', { name: 'Controls' }).click();
    await expect(page).toHaveURL(/\/sdr-manager\/[^/]+\/controls$/);
    await expect(page.getByText('Connect the receiver to see its settings and change them.')).toBeVisible();
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Disconnect', exact: true })).toBeVisible();

    // Never configured: the first request carries the frequency, the sample rate and the gain together.
    await expect(page.getByText(/This receiver was never configured/)).toBeVisible();
    await page.getByRole('button', { name: 'Apply the first configuration' }).click();
    await expect(page.getByRole('button', { name: 'Apply', exact: true })).toBeDisabled();
    const frequency = page.getByRole('textbox', { name: 'Center frequency' });
    await expect(frequency).toHaveValue('137.5');

    // Tunes: only the frequency changes, and the receiver reports the applied value back.
    await frequency.fill('137.9125');
    await page.getByRole('button', { name: 'Apply', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Apply', exact: true })).toBeDisabled();
    // The address keeps the receiver and the section.
    await page.reload();
    await expect(page.getByRole('textbox', { name: 'Center frequency' })).toHaveValue('137.9125');

    // The receiver reports its capabilities: what it lacks is said, not hidden.
    await page.getByRole('tab', { name: 'Capabilities' }).click();
    await expect(page.getByText('Reported now by the open receiver.')).toBeVisible();

    const violations = (await new AxeBuilder({ page }).analyze()).violations;
    expect(violations.map((violation) => violation.id)).toEqual([]);

    // Disconnects.
    await page.getByRole('button', { name: 'Disconnect', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Connect', exact: true })).toBeVisible();
  });

  test('asks for a confirmation before the Bias-T is switched on', async ({ page }) => {
    await page.goto('/sdr-manager');
    await page.getByRole('tab', { name: 'Controls' }).click();
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
    // The settings of the first test are stored and applied again on connect.
    const bias = page.getByRole('switch', { name: /Bias-T/ });
    await expect(bias).toBeVisible();
    await bias.click({ force: true });
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Power the antenna input?');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(bias).not.toBeChecked();
    await page.getByRole('button', { name: 'Disconnect', exact: true }).click();
  });
});
