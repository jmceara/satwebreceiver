// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, test } from './fixtures';

/**
 * The easy mode of the colour images (task 252) through the real binary: the configuration of the
 * switches reaches the runner, the panel under Configuration → Images says what is on and shows the
 * counters the monitoring measures, and nothing is shown as produced before a scan arrives. (A scan
 * reaches the runner only through a reception: the production of the images from scans is covered by
 * the tests of the Image Manager with the real store, database and workers.)
 */
test.describe.configure({ mode: 'serial' });
// A server of its own: a different configuration makes a new worker.
test.use({
  serverConfig: {
    schemaVersion: 1,
    images: { colourFalseColour: true, colourInfrared: false, colourRegionM2: false, colourWaitMinutes: 3 },
  },
});

interface Measurement {
  name: string;
  value: number | string | null;
  provenance: string;
}

test('the runner is running with the configured switches and counts nothing before a scan', async ({ request }) => {
  const config = (await (await request.get('/api/v1/config')).json()) as { settings: { images: Record<string, unknown> } };
  expect(config.settings.images).toMatchObject({
    colourFalseColour: true,
    colourInfrared: false,
    colourRegionFd: true,
    colourRegionM1: true,
    colourRegionM2: false,
    colourWaitMinutes: 3,
  });
  await expect
    .poll(async () => {
      const snapshot = (await (await request.get('/api/v1/monitor/snapshot')).json()) as { measurements: Measurement[] };
      return snapshot.measurements.filter((m) => m.name.startsWith('images.colour.')).length;
    })
    .toBe(6);
  const snapshot = (await (await request.get('/api/v1/monitor/snapshot')).json()) as { measurements: Measurement[] };
  for (const name of ['waiting', 'done', 'skipped', 'given_up', 'failed', 'dropped']) {
    const measurement = snapshot.measurements.find((m) => m.name === `images.colour.${name}`);
    expect(measurement?.value, name).toBe(0);
    expect(measurement?.provenance, name).toBe('measured');
  }
  // No scan arrived: no enhanced version exists.
  const products = (await (await request.get('/api/v1/products?type=enhanced&limit=5')).json()) as { items: unknown[] };
  expect(products.items).toHaveLength(0);
});

test('the Images section says what is on, shows the counters and says the borders are not drawn', async ({ page }) => {
  await page.goto('/configuration?section=images');
  const state = page.getByTestId('colour-images-state');
  await expect(state).toContainText('Making false colour for FD, M1');
  await expect(state).not.toContainText('M2');
  const counters = page.getByTestId('colour-images-counters');
  await expect(counters).toBeVisible();
  await expect(counters.getByText('Colour images made')).toBeVisible();
  await expect(page.getByText(/Map borders are not drawn yet/)).toBeVisible();
  await expect(page.getByText(/not a calibrated measurement/)).toBeVisible();
  // The switches are fields of the form, off or on as configured.
  await expect(page.getByRole('switch', { name: 'False colour images (easy mode)' })).toBeChecked();
  await expect(page.getByRole('switch', { name: 'Enhanced infrared images (easy mode)' })).not.toBeChecked();
  await page.getByRole('link', { name: /Image Enhancement/ }).click();
  await expect(page).toHaveURL(/\/image-enhancement/);
});

test('the panel fits a phone and keeps the same words', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await page.goto('/configuration?section=images');
  await expect(page.getByTestId('colour-images-counters')).toBeVisible();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});
