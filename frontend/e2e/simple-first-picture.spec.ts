// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';

/** The last step of the first run (task 442) on a station that has no picture and does not colour the ones it receives. */

test.use({
  serverTag: 'simple-first-picture',
  serverConfig: {
    schemaVersion: 1,
    sdr: { simulatedDevicesEnabled: true },
    // A reception that does not run: the first run is over, and there is no signal.
    antenna: { station: { latitude: 19.43, longitude: -99.13 } },
    pipelines: {
      instances: {
        live: { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { device: 'simulated:sn:SIM-demo' }, satellite: 'goes-19', autostart: false },
      },
    },
  },
});

const title = (page: Page) => page.getByRole('heading', { level: 1 });

async function check(page: Page, what: string): Promise<void> {
  expect(await layoutProblems(page), what).toEqual([]);
  expect((await new AxeBuilder({ page }).analyze()).violations.map(({ id }) => id), what).toEqual([]);
}

for (const [width, height, theme] of [
  [360, 740, 'dark'],
  [390, 844, 'light'],
  [820, 1180, 'light'],
  [1440, 900, 'dark'],
] as const)
  test(`every state fits and is accessible, ${String(width)} px, ${theme}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.addInitScript((chosen) => {
      window.localStorage.setItem('swr.theme', chosen);
    }, theme);
    await page.goto('/simple/first-picture');
    await expect(title(page)).toHaveText('Done, now just wait');
    await expect(page.getByText('The colour pictures are turned off')).toBeVisible();
    await check(page, 'waiting');
    await page.goto('/simple/first-picture?later=1');
    await expect(title(page)).toHaveText('Only the antenna is left');
    await check(page, 'antenna for later');
    await page.goto('/simple');
    await expect(title(page)).toHaveText('The antenna is not pointed yet');
    await check(page, 'images without a picture');
  });

test('says that the colour pictures are off and turns them on', async ({ page, request }) => {
  await page.goto('/simple/first-picture');
  await page.getByRole('button', { name: 'Turn them on' }).click();
  await expect(page.getByText('The colour pictures are turned off')).toHaveCount(0);
  const { settings } = (await (await request.get('/api/v1/config')).json()) as { settings: { images: unknown } };
  expect(settings.images).toMatchObject({ enhancedProducts: true });
  await page.getByRole('link', { name: 'Go to the images' }).click();
  await expect(page).toHaveURL(/\/simple$/);
  await expect(page.getByText('The colour pictures are turned off')).toHaveCount(0);
});
