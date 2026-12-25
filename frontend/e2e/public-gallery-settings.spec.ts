// SPDX-License-Identifier: GPL-3.0-or-later

import type { APIRequestContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { checkBothThemes } from './support/publicGallery';

/**
 * Configuration, Images: the public gallery inside the page (tasks 390, 400 and 401). One Save for the whole page, Select all in every
 * group, the state of the changes that are not saved, a save that is refused, and the animations a new station publishes.
 */
test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'public-gallery-settings' });

interface Gallery {
  enabled: boolean;
  title: string;
  products: string[];
}

const gallery = async (request: APIRequestContext) => ((await (await request.get('/api/v1/config')).json()) as { settings: { images: { publicGallery: Gallery } } }).settings.images.publicGallery;

async function open(page: Page) {
  await page.goto('/configuration');
  await page.getByRole('navigation', { name: 'Configuration sections' }).getByRole('button', { name: 'Images', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Public gallery' })).toBeVisible();
}

const panel = (page: Page) => page.getByRole('region', { name: 'Public gallery' });

test('a new station publishes the animations of its rules once the gallery is on', async ({ page }) => {
  await open(page);
  await expect(panel(page).getByRole('switch', { name: 'Publish the public gallery' })).not.toBeChecked();
  const boxes = panel(page).getByRole('group', { name: 'Animations', exact: true }).getByRole('checkbox');
  expect(await boxes.count()).toBeGreaterThan(0);
  for (const box of await boxes.all()) await expect(box).toBeChecked();
});

test('one Save stores the whole page, with the choice of every group', async ({ page, request }) => {
  await open(page);
  await expect(page.getByRole('button', { name: 'Save', exact: true })).toHaveCount(1);
  await expect(panel(page).getByRole('button', { name: /save/i })).toHaveCount(0);
  await expect(page.getByText('No unsaved changes')).toBeVisible();

  for (const name of ['Colour products', 'Animations']) {
    const group = panel(page).getByRole('group', { name, exact: true });
    const total = await group.getByRole('checkbox').count();
    // One button for both: it chooses all while one is missing, and none when all are chosen.
    const all = group.getByRole('button', { name: `Select all of ${name}`, exact: true });
    const none = group.getByRole('button', { name: `Unselect all of ${name}`, exact: true });
    if (await none.isVisible()) await none.click();
    await expect(all).toBeVisible();
    await all.click();
    await expect(group.getByRole('checkbox', { checked: true })).toHaveCount(total);
    await none.click();
    await expect(group.getByRole('checkbox', { checked: true })).toHaveCount(0);
    await all.click();
  }
  await panel(page).getByRole('group', { name: 'Animations', exact: true }).getByRole('button', { name: 'Unselect all of Animations' }).click();
  await panel(page).getByRole('switch', { name: 'Publish the public gallery' }).press('Space');
  await panel(page).getByLabel('Page title').fill('Synthetic station');
  await expect(page.getByText(/unsaved change/)).toBeVisible();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('No unsaved changes')).toBeVisible();

  const saved = await gallery(request);
  expect(saved).toMatchObject({ enabled: true, title: 'Synthetic station' });
  expect(saved.products.filter((selector) => selector.startsWith('rule:')).length).toBeGreaterThan(0);
  expect(saved.products.filter((selector) => selector.startsWith('animation:'))).toEqual([]);
  // What was saved stays as it was chosen: the animations do not come back.
  await open(page);
  await expect(panel(page).getByRole('group', { name: 'Animations', exact: true }).getByRole('checkbox', { checked: true })).toHaveCount(0);
});

test('a save that is refused says why and keeps what was typed', async ({ page, request }) => {
  await open(page);
  await panel(page).getByLabel('Days of images shown').fill('0');
  await panel(page).getByLabel('Page title').fill('Not saved yet');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(panel(page).getByText('Use a whole number from 1 to 365.')).toBeVisible();
  await panel(page).getByLabel('Days of images shown').fill('5');

  await page.route('**/api/v1/config/sections/images', (route) =>
    route.fulfill({ status: 500, json: { error: { code: 'api.internal_error', class: 'internal', message: 'The disk is full', requestId: 'e2e' } } }),
  );
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The settings were not saved').or(page.getByText(/could not be saved|was not saved/)).first()).toBeVisible();
  await expect(panel(page).getByLabel('Page title')).toHaveValue('Not saved yet');
  await checkBothThemes(page, 'refused');
  await page.unroute('**/api/v1/config/sections/images');
  expect((await gallery(request)).title).toBe('Synthetic station');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('No unsaved changes')).toBeVisible();
  expect((await gallery(request)).title).toBe('Not saved yet');
});
