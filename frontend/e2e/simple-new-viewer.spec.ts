// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';
import { makeColouredScans } from './support/colouredScans';
import { layoutProblems } from './support/layoutAudit';
import { loaded } from './support/pictures';

/**
 * The whole way of a new viewer (task 445): a clean data folder, a browser that never opened the station, and only its address.
 * The receiver is the simulated one, which receives no pictures: the two parts of a scan are put in the store, and the station
 * colours them.
 */

test.use({ serverTag: 'simple-new-viewer', viewport: { width: 390, height: 844 }, serverConfig: { schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } } });

test('from the address of the station to the first picture', async ({ page, request, server }) => {
  test.setTimeout(180_000);
  const title = page.getByRole('heading', { level: 1 });
  const next = page.getByRole('button', { name: 'Continue' });
  const check = async (what: string) => {
    expect(await layoutProblems(page), what).toEqual([]);
    expect((await new AxeBuilder({ page }).analyze()).violations.map(({ id }) => id), what).toEqual([]);
  };

  await page.goto('/');
  await expect(title).toHaveText('Where are you?');
  await check('place');
  await page.getByLabel('Or type your city').fill('sao paulo');
  await page.getByRole('button', { name: 'São Paulo, Brazil' }).click();
  await next.click();
  await expect(title).toHaveText('Which satellite?');
  await expect(page.locator('.sm-best b')).toHaveText('GOES-19');
  await check('satellite');
  await next.click();
  await expect(page.getByText('Found and ready')).toBeVisible();
  await check('receiver');
  await next.click();

  await expect(page).toHaveURL(/\/simple\/antenna\/align/);
  await expect(title).toHaveText('Point the antenna');
  await check('antenna');
  await page.getByRole('link', { name: 'Do it later' }).click();
  await expect(title).toHaveText('Only the antenna is left');
  await check('antenna for later');
  await page.getByRole('link', { name: 'Point the antenna now' }).click();
  await page.getByRole('link', { name: 'It is aligned' }).click();
  await expect(title).toHaveText('Done, now just wait');
  await expect(page.getByText('The colour pictures are turned off')).toHaveCount(0);
  await check('first picture');

  const half = 30 * 60_000;
  await makeColouredScans(request, server, [new Date(Math.floor(Date.now() / half) * half - half).toISOString().replace('.000', '')]);
  await page.getByRole('link', { name: 'Go to the images' }).click();
  await expect(title).toHaveText(/^The Earth (now|at \d\d:\d\d)$/, { timeout: 30_000 });
  await loaded(page.locator('.sm-hero-picture img'));
  await check('images');

  // From now on the address of the station opens the pictures, also in another tab; the dashboard is not in the way.
  const again = await page.context().newPage();
  await again.goto('/');
  await expect(again).toHaveURL(/\/simple$/);
  await expect(again.locator('.sm-hero-picture img')).toBeVisible();
});
