// SPDX-License-Identifier: GPL-3.0-or-later

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext } from '@playwright/test';

import { expect, test } from './fixtures';
import { grayscalePng } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'comparison-fade' });

test.describe.configure({ mode: 'serial' });

/**
 * Four scans of two product lines (channels C13 and C02), the second 20 seconds after the first, in pictures
 * large enough to compose. Both tests use it, because they share one server.
 */
function writeTwoLineStore(dataDir: string): void {
  const directory = join(dataDir, 'products', 'goes-19', '2026', '11', '14', 'image-abi');
  mkdirSync(directory, { recursive: true });
  for (const [channel, seconds] of [['C13', '00'], ['C02', '20']] as const) {
    for (let n = 0; n < 4; n += 1) {
      const name = `${channel}-${String(n)}.png`;
      writeFileSync(join(directory, name), grayscalePng(240, 180, n + (channel === 'C02' ? 4 : 0)));
      writeFileSync(
        join(directory, `${name}.record`),
        [
          'format=swr-product-record/1',
          `product=${name}`,
          'type=image-abi',
          'status=complete',
          'image.satellite=GOES-19',
          `image.channel=${channel}`,
          'image.region=Full Disk',
          `image.time_utc=2026-11-14T12:${String(n * 10).padStart(2, '0')}:${seconds}Z`,
          'image.format=png',
          '',
        ].join('\n'),
      );
    }
  }
}

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

async function twoProducts(request: APIRequestContext): Promise<[string, string]> {
  const answer = await request.get('/api/v1/products?media=image&limit=2');
  const { items } = (await answer.json()) as { items: { id: string }[] };
  const [a, b] = items;
  expect(a).toBeDefined();
  expect(b).toBeDefined();
  return [a?.id ?? '', b?.id ?? ''];
}

test.describe('The fade of the Image Comparison served by the real binary', () => {
  test('draws B over A with an opacity set by a slider that the keyboard moves, kept in the address', async ({
    page,
    request,
    server,
  }) => {
    writeTwoLineStore(server.dataDir);
    await reindex(request, server.url);
    const [a, b] = await twoProducts(request);

    await page.goto(`/image-comparison?a=${a}&b=${b}`);
    await expect(page.locator('.comparison-pane .viewer-image')).toHaveCount(2, { timeout: 20_000 });
    await page.getByRole('radio', { name: 'Fade' }).click();
    await expect(page).toHaveURL(/mode=fade/);
    await expect(page.locator('.viewer-layer-zoom img')).toHaveCount(2, { timeout: 20_000 });

    const slider = page.getByRole('slider', { name: 'Opacity of image B' });
    await expect(slider).toHaveValue('50');
    const upper = page.locator('.comparison-fade-b');
    await expect.poll(() => upper.evaluate((element) => (element as HTMLElement).style.opacity)).toBe('0.5');
    // The default is not in the address.
    expect(new URL(page.url()).searchParams.has('opacity')).toBe(false);

    await slider.focus();
    await page.keyboard.press('ArrowRight');
    await expect(slider).toHaveValue('51');
    await expect(page.getByText('51 %')).toBeVisible();
    await expect.poll(() => new URL(page.url()).searchParams.get('opacity')).toBe('51');
    await page.keyboard.press('End');
    await expect(slider).toHaveValue('100');
    await page.keyboard.press('Home');
    await expect(slider).toHaveValue('0');
    await expect.poll(() => upper.evaluate((element) => (element as HTMLElement).style.opacity)).toBe('0');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await expect.poll(() => new URL(page.url()).searchParams.get('opacity')).toBe('2');

    // Zoom applies to the one layer both images share.
    const layer = page.locator('.viewer-layer-zoom').first();
    const before = await layer.evaluate((element) => (element as HTMLElement).style.transform);
    await page.getByRole('button', { name: 'Zoom in' }).click();
    await expect.poll(() => layer.evaluate((element) => (element as HTMLElement).style.transform)).not.toBe(before);

    const accessibility = await new AxeBuilder({ page }).analyze();
    expect(accessibility.violations).toEqual([]);

    // A reload restores the mode and the opacity.
    await page.reload();
    await expect(page.getByRole('radio', { name: 'Fade' })).toBeChecked();
    await expect(page.getByRole('slider', { name: 'Opacity of image B' })).toHaveValue('2');
  });

  test('makes a two-panel animation and a contact sheet of two product lines, with the capabilities of the real server', async ({
    page,
    request,
    server,
  }) => {
    writeTwoLineStore(server.dataDir);
    await reindex(request, server.url);
    const all = (await (await request.get('/api/v1/products?media=image&limit=50')).json()) as {
      items: { id: string; channel: string; time: string }[];
    };
    const a = all.items.find((item) => item.channel === 'C13' && item.time.startsWith('2026-11-14T12:00:00'))?.id;
    const b = all.items.find((item) => item.channel === 'C02' && item.time.startsWith('2026-11-14T12:00:20'))?.id;
    expect(a).toBeDefined();
    expect(b).toBeDefined();

    await page.goto(`/image-comparison?a=${a ?? ''}&b=${b ?? ''}`);
    await expect(page.locator('.comparison-pane .viewer-image')).toHaveCount(2, { timeout: 20_000 });
    await page.getByRole('button', { name: 'Compare in an animation or a contact sheet' }).click();
    const dialog = page.getByRole('dialog', { name: 'Compare products' });
    await expect(dialog.getByRole('group', { name: 'What to make' })).toBeVisible();
    // The other line is ticked, its frames are matched to the scans of the first one and the preview shows both pictures.
    await expect(dialog.getByRole('checkbox', { name: /Channel C02/ })).toBeChecked();
    await expect(dialog.getByText(/4 of 4 frames matched, 0 gaps\./)).toBeVisible();
    await expect(dialog.locator('.compare-tile img')).toHaveCount(2);
    await expect
      .poll(() => dialog.locator('.compare-tile img').evaluateAll((images) => images.every((image) => (image as HTMLImageElement).naturalWidth > 0)))
      .toBe(true);
    const accessibility = await new AxeBuilder({ page }).analyze();
    expect(accessibility.violations).toEqual([]);

    // A phone: nothing of the dialog is wider than the screen, in any kind.
    await page.setViewportSize({ width: 360, height: 780 });
    for (const kind of [/Transition/, /Contact sheet/, /Side by side or in a grid/]) {
      await dialog.getByRole('radio', { name: kind }).check();
      await expect
        .poll(() => dialog.locator('.modal-body').evaluate((body) => body.scrollWidth <= body.clientWidth))
        .toBe(true);
    }
    await page.setViewportSize({ width: 1280, height: 720 });

    // The animation: a job like an export, then the file to download.
    await dialog.getByRole('button', { name: 'Make the animation' }).click();
    await expect(dialog.getByText('The GIF file is ready')).toBeVisible({ timeout: 60_000 });
    const download = dialog.getByRole('link', { name: 'Download the GIF file' });
    const href = (await download.getAttribute('href')) ?? '';
    expect(href).toMatch(/^\/api\/v1\/products\/[0-9a-f]{32}\/download$/);
    const gif = await request.get(href);
    expect(gif.status()).toBe(200);
    expect(gif.headers()['content-type']).toContain('image/gif');

    // The contact sheet of the two images themselves.
    await dialog.getByRole('button', { name: 'Export again' }).click();
    await dialog.getByRole('radio', { name: /Contact sheet/ }).check();
    await expect(dialog.getByLabel('Scan', { exact: true })).toHaveValue(a ?? '');
    await dialog.getByRole('button', { name: 'Make the contact sheet' }).click();
    await expect(dialog.getByText('The PNG file is ready')).toBeVisible({ timeout: 60_000 });
    const sheet = (await dialog.getByRole('link', { name: 'Download the PNG file' }).getAttribute('href')) ?? '';
    const png = await request.get(sheet);
    expect(png.status()).toBe(200);
    expect(png.headers()['content-type']).toContain('image/png');
    await expect(dialog.getByRole('link', { name: 'Open in the Image Viewer' })).toBeVisible();
  });
});
