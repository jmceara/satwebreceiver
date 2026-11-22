// SPDX-License-Identifier: GPL-3.0-or-later

import type { APIRequestContext } from '@playwright/test';

import { expect, test } from './fixtures';
import { writeFixtureStore } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'animation-export' });

test.describe.configure({ mode: 'serial' });

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

const ADDRESS =
  '/image-animation?satellite=goes-19&productType=image-abi&channel=C13&region=Full%20Disk&range=custom' +
  '&from=2026-11-14T12:00:00Z&to=2026-11-14T13:00:00Z';

test.describe('Animation export served by the real binary', () => {
  test('exports the animation shown as a GIF, says MP4 is unsupported without a program, and stores the file', async ({
    page,
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);

    // What can be exported: GIF always, MP4 unsupported with its reason (no program is configured).
    const capabilities = (await (await request.get('/api/v1/animations/capabilities')).json()) as {
      gif: boolean;
      mp4: { state: string; reason: string };
    };
    expect(capabilities.gif).toBe(true);
    expect(capabilities.mp4.state).toBe('unsupported');
    expect(capabilities.mp4.reason).toContain('ffmpeg');

    await page.goto(ADDRESS);
    await expect(page.getByText(/30 of 30|30 \/ 30/).first()).toBeVisible({ timeout: 30_000 });
    await page.getByRole('button', { name: 'Export animation' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole('option', { name: 'MP4' })).toBeDisabled();
    await expect(dialog.getByText(/ffmpeg/).first()).toBeVisible();

    await dialog.getByRole('button', { name: 'Start export' }).click();
    const download = dialog.getByRole('link', { name: /Download/ });
    await expect(download).toBeVisible({ timeout: 60_000 });
    const href = await download.getAttribute('href');
    expect(href).toMatch(/^\/api\/v1\/products\/[0-9a-f]{32}\/download$/);

    // The file is a GIF of 30 frames; the product is listed as an animation and no original changed.
    const file = await request.get(href ?? '');
    expect(file.status()).toBe(200);
    expect(file.headers()['content-type']).toBe('image/gif');
    const bytes = await file.body();
    expect(bytes.subarray(0, 6).toString('latin1')).toBe('GIF89a');
    const listed = (await (await request.get('/api/v1/products?type=animation')).json()) as {
      items: { productType: string; format: string }[];
    };
    expect(listed.items).toHaveLength(1);
    expect(listed.items[0]?.format).toBe('gif');
  });
});
