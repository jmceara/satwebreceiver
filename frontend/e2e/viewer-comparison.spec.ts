// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext } from '@playwright/test';

import { expect, test } from './fixtures';
import { writeFixtureStore } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'viewer-comparison' });

test.describe.configure({ mode: 'serial' });

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

test.describe('Image comparison served by the real binary', () => {
  test('selects two in the gallery, compares in every mode, zooms both and keeps the comparison on reload', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);

    await page.goto('/image-gallery');
    await page.getByRole('button', { name: 'Select to compare' }).click();
    const boxes = page.getByRole('checkbox', { name: /^Select for comparison/ });
    await boxes.nth(0).click();
    await expect(page.getByRole('link', { name: 'Compare' })).toHaveCount(0);
    await boxes.nth(1).click();
    // A third image is refused: its box is disabled and the bar says why.
    await expect(boxes.nth(2)).toBeDisabled();
    await expect(page.getByText('Two images are selected. Clear one to choose another.')).toBeVisible();
    await page.getByRole('link', { name: 'Compare' }).click();

    await expect(page).toHaveURL(/\/image-comparison\?.*a=[0-9a-f]{32}&b=[0-9a-f]{32}/);
    await expect(page.locator('.comparison-pane .viewer-image')).toHaveCount(2, { timeout: 20_000 });
    await expect(page.getByRole('region', { name: 'Details of image A' })).toContainText('goes-19');
    await expect(page.getByRole('region', { name: 'Details of image B' })).toContainText('goes-19');
    await expect(page.getByText(/aligned by pixel position, not by geographic position/)).toBeVisible();

    // Swipe: the divider is a slider, operable by keyboard.
    await page.getByRole('radio', { name: 'Swipe' }).click();
    await expect(page).toHaveURL(/mode=swipe/);
    const slider = page.getByRole('slider', { name: 'Divider position' });
    await expect(page.locator('.viewer-layer-zoom img')).toHaveCount(2, { timeout: 20_000 });
    await slider.focus();
    await page.keyboard.press('ArrowRight');
    await expect(page.getByText('51 %')).toBeVisible();
    await page.keyboard.press('End');
    await expect(page.getByText('100 %', { exact: true }).first()).toBeVisible();

    // Alternate: one image at a time, always said in text.
    await page.getByRole('radio', { name: 'Alternate' }).click();
    await expect(page.getByText('Showing image A')).toBeVisible();
    await page.getByRole('button', { name: 'Show image B' }).click();
    await expect(page.getByText('Showing image B')).toBeVisible();

    // Zoom applies to the one layer both images share; the transform changes.
    const layer = page.locator('.viewer-layer-zoom').first();
    const before = await layer.evaluate((element) => (element as HTMLElement).style.transform);
    await page.getByRole('button', { name: 'Zoom in' }).click();
    await expect.poll(() => layer.evaluate((element) => (element as HTMLElement).style.transform)).not.toBe(before);

    const accessibility = await new AxeBuilder({ page }).analyze();
    expect(accessibility.violations).toEqual([]);

    // Reload restores the same comparison and mode.
    const address = page.url();
    await page.reload();
    await expect(page).toHaveURL(address);
    await expect(page.getByRole('radio', { name: 'Alternate' })).toBeChecked();
    await expect(page.locator('.viewer-layer-zoom img')).toHaveCount(2, { timeout: 20_000 });

    // Side by side with linked zoom: both panes move together.
    await page.getByRole('radio', { name: 'Side by side' }).click();
    await expect(page.locator('.comparison-pane .viewer-image')).toHaveCount(2, { timeout: 20_000 });
    await page.getByRole('button', { name: 'Zoom in' }).click();
    const transforms = await page
      .locator('.comparison-pane .viewer-layer-zoom')
      .evaluateAll((elements) => elements.map((element) => (element as HTMLElement).style.transform));
    expect(transforms).toHaveLength(2);
    expect(transforms[0]).toBe(transforms[1]);

    // Swap, then leave to the gallery that keeps its state.
    const [a, b] = [new URL(page.url()).searchParams.get('a'), new URL(page.url()).searchParams.get('b')];
    await page.getByRole('button', { name: 'Swap A and B' }).click();
    await expect.poll(() => new URL(page.url()).searchParams.get('a')).toBe(b);
    expect(new URL(page.url()).searchParams.get('b')).toBe(a);
    await page.getByRole('link', { name: 'Back to the gallery' }).first().click();
    await expect(page).toHaveURL(/\/image-gallery/);
  });

  test('opens the picker from the viewer, pre-filtered, and compares', async ({ page, request, server }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);
    await page.goto('/image-gallery');
    await page.locator('.thumb-card').first().getByRole('link').click();
    await expect(page.locator('.viewer-image')).toBeVisible({ timeout: 20_000 });
    await page.getByRole('button', { name: 'Compare with…' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('switch', { name: 'Same satellite, channel and region' })).toBeChecked();
    await dialog.locator('.picker-item').first().click();
    await expect(page).toHaveURL(/\/image-comparison\?.*a=[0-9a-f]{32}&b=[0-9a-f]{32}/);
    await expect(page.locator('.comparison-pane .viewer-image')).toHaveCount(2, { timeout: 20_000 });

    // An unknown identifier shows the not found state for that side only.
    const a = new URL(page.url()).searchParams.get('a');
    await page.goto(`/image-comparison?a=${a ?? ''}&b=${'0'.repeat(32)}`);
    await expect(page.getByText('Image B not found')).toBeVisible();
    await expect(page.getByRole('region', { name: 'Details of image A' })).toContainText('goes-19');
  });
});
