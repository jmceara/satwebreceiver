// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { APIRequestContext, Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';

/**
 * The Simple mode as an application of its own (task 439, ADR-046) against the real binary: every setting is saved and read
 * back, the mode changes both ways, the keyboard reaches everything, and the three screens fit every size in both
 * themes and languages. The way of a new viewer from `/` is in `simple-new-viewer.spec.ts`.
 */

// The simulated receiver (docs/modules/swr-sdr-hal.md#simulated-driver): it receives nothing, so there is no signal.
const DEVICE = 'simulated:sn:SIM-demo';
const SCREENS = ['/simple', '/simple/antenna', '/simple/settings'] as const;

test.use({
  serverTag: 'simple-app',
  serverConfig: {
    schemaVersion: 1,
    sdr: {
      simulatedDevicesEnabled: true,
      devices: {
        [DEVICE]: {
          connectAtStartup: false,
          settings: {
            frequencyHz: 1_694_100_000,
            sampleRate: 2_000_000,
            bandwidthHz: null,
            gain: { mode: 'overall', db: 20 },
            agc: null,
            format: 'cf32',
            deviceSettings: {},
          },
        },
      },
    },
    // Mexico City: both satellites that can be received are in its sky.
    antenna: { station: { latitude: 19.43, longitude: -99.13 } },
    pipelines: {
      instances: {
        live: { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { device: DEVICE }, satellite: 'goes-19', autostart: false },
      },
    },
  },
});

const row = (page: Page, name: RegExp) => page.locator('button.sm-row', { hasText: name });
const sheet = (page: Page) => page.getByRole('dialog');
const saved = (page: Page) => expect(page.locator('.sm-toast')).toHaveText('Saved');

async function openSettings(page: Page): Promise<void> {
  await page.goto('/simple/settings');
  await expect(row(page, /^Satellite/)).toContainText(/GOES-1/);
  await expect(page.locator('.sm-disk')).toBeVisible();
}

async function settingsOf(request: APIRequestContext): Promise<Record<string, Record<string, unknown>>> {
  return ((await (await request.get('/api/v1/config')).json()) as { settings: Record<string, Record<string, unknown>> }).settings;
}

test.describe('the settings of the station', () => {
  test.describe.configure({ mode: 'serial' });

  test('saves the location, and shows it after a reload', async ({ page, request }) => {
    await openSettings(page);
    await row(page, /^Location/).click();
    await sheet(page).getByLabel('Or type your city').fill('guadalaj');
    await sheet(page).getByRole('button', { name: 'Guadalajara, Mexico' }).click();
    await sheet(page).getByRole('button', { name: 'Use this place' }).click();
    await saved(page);
    await expect(row(page, /^Location/)).toContainText('Guadalajara, Mexico');
    await page.reload();
    await expect(row(page, /^Location/)).toContainText('Guadalajara, Mexico');
    expect((await settingsOf(request))['antenna']).toMatchObject({ station: { latitude: 20.67, longitude: -103.35 } });
  });

  test('takes the location of the device', async ({ page, context, baseURL }) => {
    await context.grantPermissions(['geolocation'], { origin: baseURL });
    await context.setGeolocation({ latitude: 19.43, longitude: -99.13 });
    await openSettings(page);
    await row(page, /^Location/).click();
    await sheet(page).getByRole('button', { name: 'Use the location of this device' }).click();
    await expect(sheet(page).getByText('Mexico City, Mexico')).toBeVisible();
    await sheet(page).getByRole('button', { name: 'Use this place' }).click();
    await saved(page);
    await expect(row(page, /^Location/)).toContainText('Mexico City, Mexico');
  });

  test('offers the satellites the station sees, saves the one chosen and leads to the antenna', async ({ page, request }) => {
    await openSettings(page);
    await expect(row(page, /^Satellite/)).toContainText('GOES-19, the best for your location');
    await row(page, /^Satellite/).click();
    await expect(sheet(page).locator('.sm-choice b')).toHaveText(['GOES-19', 'GOES-18']);
    await expect(sheet(page).locator('.sm-refused b')).toHaveText(['GOES-16', 'Himawari through JCSAT-2B', 'Meteor-M N2-4', 'Meteor-M N2-3']);
    await sheet(page).locator('.sm-choice', { hasText: 'Shows the Pacific' }).click();
    await sheet(page).getByRole('button', { name: 'Change and point the antenna' }).click();
    await expect(page).toHaveURL(/\/simple\/antenna\/align$/);
    await openSettings(page);
    await expect(row(page, /^Satellite/)).toContainText('GOES-18');
    expect((await settingsOf(request))['pipelines']).toMatchObject({ instances: { live: { satellite: 'goes-18', autostart: false } } });
  });

  test('finds the receiver and names it as a simulated one', async ({ page }) => {
    await openSettings(page);
    await expect(row(page, /^Receiver/)).toContainText('(simulated), stopped');
    await row(page, /^Receiver/).click();
    await expect(sheet(page).getByText('Found and ready')).toBeVisible();
    await sheet(page).getByRole('button', { name: 'Use this receiver' }).click();
    await expect(sheet(page)).toHaveCount(0);
  });

  test('turns the power through the cable on after the question, and off at once', async ({ page, request }) => {
    const bias = page.getByRole('switch', { name: /Bias-T/ });
    const stored = async () => ((await settingsOf(request))['sdr'] as { devices?: Record<string, { biasTee?: boolean }> }).devices?.[DEVICE]?.biasTee;
    await openSettings(page);
    await expect(bias).toBeEnabled();
    await bias.click();
    await sheet(page).getByRole('button', { name: 'Leave it off' }).click();
    await expect(bias).not.toBeChecked();
    await bias.click();
    await sheet(page).getByRole('button', { name: 'I have the amplifier, turn on' }).click();
    await expect(bias).toBeChecked();
    expect(await stored()).toBe(true);
    await page.reload();
    await expect(bias).toBeChecked();
    // The same with the receiver open: the station changes it live and keeps it.
    const connected = await page.evaluate(
      async (id) => (await fetch(`/api/v1/sdr/devices/${encodeURIComponent(id)}/connect`, { method: 'POST' })).status,
      DEVICE,
    );
    expect(connected).toBe(200);
    await page.reload();
    await expect(bias).toBeChecked();
    await bias.click();
    await expect(sheet(page)).toHaveCount(0);
    await expect(bias).not.toBeChecked();
    expect(await stored()).not.toBe(true);
  });

  test('keeps the pictures for the time chosen, and the station deletes the older ones by it', async ({ page, request }) => {
    await openSettings(page);
    await expect(row(page, /^Keep pictures for/)).toContainText('2 days');
    await row(page, /^Keep pictures for/).click();
    await expect(sheet(page).locator('.sm-choice p')).toHaveText(['Takes about 5 GB', 'Takes about 17 GB', 'Takes about 71 GB']);
    await sheet(page).locator('.sm-choice', { hasText: '1 week' }).click();
    await sheet(page).getByRole('button', { name: 'Save' }).click();
    await saved(page);
    await page.reload();
    await expect(row(page, /^Keep pictures for/)).toContainText('1 week');
    const { policies } = (await (await request.get('/api/v1/storage/retention')).json()) as {
      policies: { id: string; enabled: boolean; maxAge?: { value: number; unit: string } }[];
    };
    for (const id of ['composite-usrg-geocolor', 'composite-usrg-geocolor-himawari9']) {
      expect(policies.find((policy) => policy.id === id)).toMatchObject({ enabled: true, maxAge: { value: 7, unit: 'days' } });
    }
  });

  test('changes the language and the theme, and keeps them', async ({ page }) => {
    await openSettings(page);
    await page.getByRole('button', { name: 'Dark' }).click();
    await page.getByRole('button', { name: 'Português' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Ajustes' })).toBeVisible();
    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: 'Ajustes' })).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
    await expect(page.locator('html')).toHaveAttribute('lang', 'pt-BR');
  });
});

test('the mode changes both ways, and each side opens where it was left', async ({ page }) => {
  await page.goto('/');
  // What a new viewer sees: the Simple mode, here at the first question because the station receives nothing yet.
  await expect(page).toHaveURL(/\/simple/);
  await expect(page.getByRole('navigation', { name: 'Main menu' })).toHaveCount(0);
  await page.goto('/logs?level=error');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

  await openSettings(page);
  await page.getByRole('switch', { name: /Advanced mode/ }).click();
  await sheet(page).getByRole('button', { name: 'Stay in Simple mode' }).click();
  await expect(page).toHaveURL(/\/simple\/settings$/);
  await page.getByRole('switch', { name: /Advanced mode/ }).click();
  await sheet(page).getByRole('button', { name: 'Turn on Advanced mode' }).click();
  await expect(page).toHaveURL(/\/logs\?level=error/);
  await expect(page.getByRole('navigation', { name: 'Main menu' }).getByRole('button', { name: 'Reception' })).toBeVisible();

  // The Advanced mode has no way into these screens, and its switch is where it was.
  await page.goto('/simple/settings');
  await expect(page).not.toHaveURL(/simple/);
  await page.goto('/configuration');
  await page.getByRole('button', { name: 'General', exact: true }).click();
  await page.locator('label.switch', { hasText: 'Advanced mode' }).click();
  await expect(page).toHaveURL(/\/simple\/settings$/);
  await expect(page.getByRole('heading', { level: 1, name: 'Settings' })).toBeVisible();
});

test('works with the keyboard alone', async ({ page }) => {
  await openSettings(page);
  const focused = (name: RegExp) => expect(page.locator(':focus')).toHaveText(name);
  // The bar, the signal and then the rows, in the order they are read.
  for (let step = 0; step < 12; step += 1) {
    await page.keyboard.press('Tab');
    if (/^Location/.test((await page.locator(':focus').textContent()) ?? '')) break;
  }
  await focused(/^Location/);
  await page.keyboard.press('Tab');
  await focused(/^Satellite/);
  await page.keyboard.press('Enter');
  await expect(sheet(page).getByRole('heading', { level: 2, name: 'Satellite' })).toBeFocused();
  // The focus goes round inside the question.
  for (let step = 0; step < 8; step += 1) {
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => document.activeElement?.closest('[role="dialog"]') !== null)).toBe(true);
  }
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toHaveCount(0);
  await focused(/^Satellite/);
});

for (const [width, height] of [
  [360, 740],
  [390, 844],
  [820, 1180],
  [1440, 900],
] as const) {
  test.describe(`${String(width)} px`, () => {
    test.use({ viewport: { width, height }, hasTouch: width < 960, isMobile: width < 960 });

    for (const theme of ['light', 'dark'] as const) {
      for (const language of ['en', 'pt-BR'] as const) {
        test(`the three screens fit and are accessible, ${theme} theme, ${language}`, async ({ page }) => {
          await page.addInitScript(
            ([chosenTheme, chosenLanguage]) => {
              window.localStorage.setItem('swr.theme', chosenTheme);
              window.localStorage.setItem('swr.language', chosenLanguage);
            },
            [theme, language] as const,
          );
          const check = async (what: string) => {
            expect(await layoutProblems(page), what).toEqual([]);
            // One size and theme at a time: the scan is the slow part.
            if (language === 'en') expect((await new AxeBuilder({ page }).analyze()).violations, what).toEqual([]);
          };
          for (const path of SCREENS) {
            await page.goto(path);
            await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
            if (path === '/simple/settings') await expect(page.locator('.sm-disk')).toBeVisible();
            await check(path);
          }
          const rows = page.locator('button.sm-row');
          await expect(rows).toHaveCount(4);
          await expect(rows.nth(1)).toContainText('GOES-1');
          for (let index = 0; index < 4; index += 1) {
            await rows.nth(index).click();
            await expect(sheet(page)).toBeVisible();
            await check(`question ${String(index + 1)}`);
            await page.keyboard.press('Escape');
            await expect(sheet(page)).toHaveCount(0);
          }
        });
      }
    }
  });
}
