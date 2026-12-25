// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';

import { expect, test } from './fixtures';
import { loaded } from './support/pictures';
import { checkBothThemes, RULES, seedGallery } from './support/publicGallery';

/**
 * The Animations section of the public gallery (tasks 392 and 401): the station makes the animations of two rules from synthetic
 * scans and publishes one. The page plays and gives that one, and neither shows nor serves the other.
 */
test.describe.configure({ mode: 'serial' });
test.use({
  serverTag: 'public-gallery-animations',
  serverConfig: {
    schemaVersion: 1,
    images: {
      enhancedProducts: true,
      enhancementRules: RULES,
      publicGallery: { enabled: true, title: 'Synthetic station', products: ['rule:loop', 'animation:loop'], maxAgeDays: 7 },
    },
  },
});

test('plays and downloads the animation that is published, and hides the one that is not', async ({ page, request, server }) => {
  test.setTimeout(180_000);
  await seedGallery(request, server, ['loop', 'hidden']);
  await page.goto('/public');
  const section = page.getByRole('region', { name: 'Animations' });
  await expect(section.getByRole('article')).toHaveCount(1);
  await expect(section).toContainText('2 frames');
  await expect(page.getByText('Unpublished loop')).toHaveCount(0);

  // Only the first frame is asked for until the visitor plays it.
  await loaded(section.locator('.pg-anim-open img'));
  const play = section.getByRole('button', { name: /^Play the animation of Synthetic loop/ });
  await play.focus();
  await page.keyboard.press('Enter');
  const [width] = await loaded(section.locator('img.pg-anim-media'));
  expect(width).toBe(640);
  await section.getByRole('button', { name: 'Close' }).click();
  await expect(play).toBeVisible();

  const download = page.waitForEvent('download');
  await section.getByRole('link', { name: 'Download' }).click();
  expect(readFileSync(await (await download).path()).subarray(0, 4).toString('latin1')).toBe('GIF8');

  const hidden = ((await (await request.get('/api/v1/products?rule=hidden&type=animation')).json()) as { items: { id: string }[] }).items[0]?.id ?? '';
  expect(hidden).not.toBe('');
  for (const path of ['animation', 'download', 'thumbnail']) expect((await request.get(`/api/v1/public/gallery/products/${hidden}/${path}`)).status(), path).toBe(404);
});

test('fits the phone, the tablet and the computer in both themes', async ({ page }) => {
  for (const width of [360, 768, 1280]) {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/public');
    await expect(page.getByRole('region', { name: 'Animations' }).getByRole('article')).toHaveCount(1);
    await checkBothThemes(page, String(width));
    await page.screenshot({ path: test.info().outputPath(`animations-${String(width)}.png`), fullPage: true });
  }
});

test('the rule editor and the selector of the gallery show the animations of the rules', async ({ page }) => {
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  await page.goto('/configuration');
  await page.getByRole('navigation', { name: 'Configuration sections' }).getByRole('button', { name: 'Images', exact: true }).click();
  const animations = page.getByRole('group', { name: 'Animations', exact: true });
  await expect(animations.getByRole('checkbox', { name: 'Synthetic loop (animation)' })).toBeChecked();
  await expect(animations.getByRole('checkbox', { name: 'Unpublished loop (animation)' })).not.toBeChecked();
  await page.goto('/enhanced-product-rules');
  await page.getByRole('button', { name: /Synthetic loop/ }).click();
  await expect(page.getByText(/UTC UTC/)).toHaveCount(0);
  await page.getByRole('tab', { name: 'Settings' }).click();
  await expect(page.getByLabel('Animation frames')).toHaveValue('2');
});
