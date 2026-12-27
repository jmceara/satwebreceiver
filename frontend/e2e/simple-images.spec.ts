// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync, statSync } from 'node:fs';

import AxeBuilder from '@axe-core/playwright';
import type { Download, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { colouredPictures, makeColouredScans } from './support/colouredScans';
import { layoutProblems } from './support/layoutAudit';
import { colouredSamples, loaded } from './support/pictures';

/**
 * *Images* of the Simple mode (task 442) with pictures that the station itself makes of synthetic parts of a scan: 12:00,
 * 12:30, 13:30 and 14:00 of one day (13:00 did not arrive) and 20:00 of the day before. The clock of the page says 14:08 of
 * that day. The station has no reception, so the signal is always missing, as it says.
 */

const DAY = '2026-11-14';
const TIMES = [`2026-11-13T20:00:00Z`, `${DAY}T12:00:00Z`, `${DAY}T12:30:00Z`, `${DAY}T13:30:00Z`, `${DAY}T14:00:00Z`];

test.use({
  serverTag: 'simple-images',
  timezoneId: 'UTC',
  serverConfig: {
    schemaVersion: 1,
    sdr: { simulatedDevicesEnabled: true },
    antenna: { station: { latitude: -23.55, longitude: -46.63 } },
    images: { enhancedProducts: true },
    // The first run is over; the reception does not run.
    pipelines: {
      instances: {
        live: { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { device: 'simulated:sn:SIM-demo' }, satellite: 'goes-19', autostart: false },
      },
    },
  },
});

const title = (page: Page) => page.getByRole('heading', { level: 1 });
const hero = (page: Page) => page.locator('.sm-hero-picture img');

test.beforeEach(async ({ page, request, server }) => {
  test.setTimeout(180_000);
  if ((await colouredPictures(request)) === 0) await makeColouredScans(request, server, TIMES);
  await page.clock.setFixedTime(`${DAY}T14:08:00Z`);
});

async function check(page: Page, what: string): Promise<void> {
  expect(await layoutProblems(page), what).toEqual([]);
  expect((await new AxeBuilder({ page }).analyze()).violations.map(({ id, nodes }) => `${id} ${nodes.map(({ html }) => html.slice(0, 120)).join(' | ')}`), what).toEqual([]);
}

/** Every state of the screen, one after the other. */
async function tour(page: Page): Promise<void> {
  await page.goto('/simple');
  await loaded(hero(page));
  await check(page, 'images');
  await page.locator('.sm-actions .sm-primary').click();
  await expect(page.getByRole('slider')).toBeVisible();
  await expect(page.locator('.sm-hero-note')).toHaveCount(0);
  await check(page, 'in motion');
  await page.locator('.sm-play > .sm-link').click();
  await page.locator('.sm-actions button').last().click();
  await loaded(page.locator('.sm-viewer img'));
  await check(page, 'full screen');
  await page.locator('.sm-viewer-picture button').click();
  const frame = page.locator('.sm-viewer-picture');
  expect(await frame.evaluate((element) => element.scrollWidth > element.clientWidth && element.scrollLeft > 0)).toBe(true);
  await page.locator('[data-share]').click();
  await expect(page.locator('.sm-sheet')).toBeVisible();
  await check(page, 'share');
}

const prefer = (page: Page, theme: string, language: string) =>
  page.addInitScript(
    ([chosenTheme, chosenLanguage]) => {
      window.localStorage.setItem('swr.theme', chosenTheme ?? '');
      window.localStorage.setItem('swr.language', chosenLanguage ?? '');
    },
    [theme, language],
  );

for (const [width, height, theme, language] of [
  [360, 740, 'light', 'pt-BR'],
  [820, 1180, 'dark', 'en'],
  [1440, 900, 'light', 'en'],
] as const)
  test(`every state fits and is accessible, ${String(width)} px, ${theme}, ${language}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await prefer(page, theme, language);
    await tour(page);
  });

test('shows the pictures of the station, the gap between them and the day before', async ({ page }) => {
  await page.goto('/simple');
  await expect(title(page)).toHaveText('The Earth at 14:00');
  await expect(page.getByText('No signal now')).toBeVisible();
  await loaded(hero(page));
  expect(await colouredSamples(hero(page))).toBeGreaterThan(1_000);
  await expect(page.locator('.sm-thumb > span:not(.picture-loading)')).toHaveText(['13:30', '12:30', '12:00']);
  // Each one says it is loading until the station has made it.
  await expect(page.locator('.sm-thumb img')).toHaveCount(3, { timeout: 60_000 });
  await expect(page.locator('.sm-thumb svg:not(.sm-disc)')).toHaveCount(3);
  await expect(page.locator('.sm-gap')).toHaveText('1 picture did not arrive between 12:30 and 13:30.');
  for (const thumb of await page.locator('.sm-thumb img').all()) {
    await thumb.scrollIntoViewIfNeeded();
    await loaded(thumb);
  }
  await page.getByRole('button', { name: 'Yesterday' }).click();
  await expect(page.locator('.sm-thumb')).toHaveText(['20:00']);
});

test('goes through the day in full screen with the keyboard', async ({ page }) => {
  await page.goto('/simple');
  await page.getByRole('button', { name: 'Full screen', exact: true }).click();
  const viewer = page.getByRole('dialog', { name: 'Full-screen picture' });
  await expect(viewer.getByText('Today, 14:00')).toBeVisible();
  await expect(viewer.getByText('Tap to zoom · NOAA GOES-19')).toBeVisible();
  const first = await viewer.locator('img').getAttribute('src');
  await page.keyboard.press('ArrowLeft');
  await expect(viewer.getByText('Today, 13:30')).toBeVisible();
  await loaded(viewer.locator('img'));
  expect(await viewer.locator('img').getAttribute('src')).not.toBe(first);
  await page.keyboard.press('Escape');
  await expect(viewer).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Full screen', exact: true })).toBeFocused();
});

test('plays the day and downloads its video', async ({ page }) => {
  await page.goto('/simple');
  await page.getByRole('button', { name: 'Watch in motion' }).click();
  await expect(page.getByText('One picture every 30 minutes. 1 did not arrive.')).toBeVisible();
  const slider = page.getByRole('slider');
  // It moves by itself, and the picture is drawn.
  await expect.poll(async () => slider.inputValue(), { intervals: [50] }).not.toBe('0');
  expect(await page.locator('.sm-hero canvas').evaluate((canvas: HTMLCanvasElement) => canvas.getContext('2d')?.getImageData(canvas.width / 2, canvas.height / 2, 1, 1).data[3])).toBe(255);
  await page.getByRole('button', { name: 'Pause' }).click();
  const coming = page.waitForEvent('download', { timeout: 60_000 });
  await page.getByRole('button', { name: 'Download video' }).click();
  const video = readFileSync(await (await coming).path());
  expect(video.subarray(0, 4).toString('latin1')).toBe('GIF8');
});

const sizeOf = async (download: Download) => statSync(await download.path()).size;

test('downloads the original on a computer', async ({ page, request }) => {
  await page.goto('/simple');
  const [newest] = ((await (await request.get('/api/v1/products?rule=usrg-geocolor&type=enhanced&sort=time&order=desc&limit=1')).json()) as { items: { sizeBytes: number }[] }).items;
  const coming = page.waitForEvent('download');
  await page.getByRole('link', { name: 'Download' }).click();
  expect(await sizeOf(await coming)).toBe(newest?.sizeBytes);
  await expect(page.getByText(/^Smaller picture/)).toHaveCount(0);
});

test('hands only the picture to the menu of the device', async ({ page }) => {
  await page.addInitScript(() => {
    Object.assign(navigator, {
      canShare: () => true,
      share: async ({ files }: { files: File[] }) => {
        const bytes = new Uint8Array((await files[0]?.arrayBuffer()) ?? new ArrayBuffer(0));
        Object.assign(window, { sent: { name: files[0]?.name, start: [...bytes.slice(0, 3)], text: new TextDecoder('latin1').decode(bytes) } });
      },
    });
  });
  await page.goto('/simple');
  await page.getByRole('button', { name: 'Share' }).click();
  await page.getByRole('button', { name: 'Choose who to send it to' }).click();
  await expect(page.locator('.sm-sheet')).toHaveCount(0);
  const sent = await page.evaluate(() => (window as unknown as { sent: { name: string; start: number[]; text: string } }).sent);
  expect(sent.name).toBe('earth-2026-11-14-1400.jpg');
  expect(sent.start).toEqual([0xff, 0xd8, 0xff]);
  // Neither the place of the station nor any other text of the file goes with it.
  expect(sent.text).not.toMatch(/Exif|xmp|46\.63/);
});

test('the notice of the disk opens the question of how long to keep the pictures', async ({ page }) => {
  // A station just started has not measured its disk yet.
  await expect
    .poll(async () => await (await page.request.get('/api/v1/monitor/snapshot')).text(), { timeout: 30_000 })
    .toMatch(/storage\.volume\d+_used_percent/);
  // Only the disk is changed: the computer that runs the tests has its own.
  await page.route('**/api/v1/monitor/snapshot', async (route) => {
    const snapshot = (await (await route.fetch()).json()) as { measurements: { name: string; value: unknown }[] };
    for (const measurement of snapshot.measurements) {
      if (/^storage\.volume\d+_used_percent$/.test(measurement.name)) measurement.value = 99;
      if (/^storage\.volume\d+_available_bytes$/.test(measurement.name)) measurement.value = 1e6;
    }
    await route.fulfill({ json: snapshot });
  });
  // A lost signal is said first, so here the reception answers as one that works.
  const now = new Date().toISOString();
  await page.route('**/api/v1/pipelines', (route) =>
    route.fulfill({
      json: {
        instances: [
          {
            name: 'live',
            plugin: 'goes-hrit',
            pipeline: 'goes-hrit-reception',
            source: 'simulated:sn:SIM-demo',
            satellite: 'goes-19',
            autostart: true,
            state: { name: 'Running', reason: null, since: now },
            lastError: null,
            restartNeeded: false,
          },
        ],
      },
    }),
  );
  let frames = 0;
  await page.route(/\/api\/v1\/[a-z/-]*signal(\?|$)/, async (route) => {
    const answer = (await (await route.fetch()).json()) as { decoder: Record<string, unknown> };
    // Frames that keep arriving: a count that stands still is read as a lost signal from the second reading on.
    frames += 100;
    const read = new Date().toISOString();
    answer.decoder = {
      ...answer.decoder,
      state: 'available',
      channelErrorRatePercent: { value: 2, provenance: null, sampledAt: read },
      framesSynchronized: { value: frames, provenance: null, sampledAt: read },
    };
    await route.fulfill({ json: answer });
  });
  // The station also pushes the real state of the reception, which would undo the one given above.
  await page.routeWebSocket(/\/api\/v1\/ws/, (socket) => {
    const station = socket.connectToServer();
    station.onMessage((message) => {
      if (!String(message).includes('pipelines.state')) socket.send(message);
    });
  });
  await page.goto('/simple');
  await expect(page.getByText('The disk is almost full')).toBeVisible();
  await check(page, 'the notice of the disk');
  await page.getByRole('link', { name: 'Free up space' }).click();
  await expect(page.getByRole('dialog', { name: 'Keep pictures for' })).toBeVisible();
});

test.describe('on a telephone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test('every state fits and is accessible', async ({ page }) => {
    await prefer(page, 'dark', 'pt-BR');
    await tour(page);
    // Lying on its side.
    await page.setViewportSize({ width: 844, height: 390 });
    await page.goto('/simple');
    await page.locator('.sm-actions button').last().click();
    await expect(page.locator('.sm-viewer .sm-original')).toBeVisible();
    await check(page, 'full screen, lying');
  });

  test('downloads the smaller picture, says both sizes and still gives the original', async ({ page, request }) => {
    await page.goto('/simple');
    const [newest] = ((await (await request.get('/api/v1/products?rule=usrg-geocolor&type=enhanced&sort=time&order=desc&limit=1')).json()) as { items: { sizeBytes: number }[] }).items;
    const original = newest?.sizeBytes ?? 0;
    const note = page.locator('.sm-hero .sm-original');
    await expect(note).toHaveText(/^Smaller picture, \d\.\d MB\.Download the original, \d\.\d MB$/, { timeout: 30_000 });
    const small = page.waitForEvent('download');
    await page.getByRole('link', { name: 'Download', exact: true }).click();
    const given = await small;
    expect(given.suggestedFilename()).toBe('earth-2026-11-14-1400.jpg');
    expect(await sizeOf(given)).toBeLessThan(original);
    expect([...readFileSync(await given.path()).subarray(0, 3)]).toEqual([0xff, 0xd8, 0xff]);
    const whole = page.waitForEvent('download');
    await page.getByRole('link', { name: /^Download the original/ }).click();
    expect(await sizeOf(await whole)).toBe(original);
  });
});

// Last: it adds a picture.
test('a new picture appears by itself', async ({ page, request, server }) => {
  await page.goto('/simple');
  await expect(title(page)).toHaveText('The Earth at 14:00');
  await makeColouredScans(request, server, [`${DAY}T14:30:00Z`]);
  // The clock of the page stands still: it moves on before the page looks, a moment after the notice.
  await page.clock.setFixedTime(`${DAY}T14:35:00Z`);
  await expect(title(page)).toHaveText('The Earth at 14:30', { timeout: 15_000 });
  await loaded(hero(page));
});
