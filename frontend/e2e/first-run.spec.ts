// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { layoutProblems } from './support/layoutAudit';

/**
 * The first run of the Simple mode (task 440) against the real binary: a station with nothing registered asks the place, the
 * satellite and the receiver, one question per screen, keeps each answer and ends with a reception.
 */

test.use({ serverTag: 'first-run', serverConfig: { schemaVersion: 1, sdr: { simulatedDevicesEnabled: true } } });

const next = (page: Page) => page.getByRole('button', { name: /^(Continue|Continuar)$/ });
const title = (page: Page) => page.getByRole('heading', { level: 1 });

test.describe('the questions', () => {
  test.describe.configure({ mode: 'serial' });

  for (const [width, theme, language] of [
    [360, 'dark', 'pt-BR'],
    [390, 'light', 'pt-BR'],
    [820, 'dark', 'en'],
    [1440, 'light', 'en'],
  ] as const)
    test(`fit ${String(width)} px, ${theme}, ${language}`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await page.addInitScript(
        ([chosenTheme, chosenLanguage]) => {
          localStorage.setItem('swr.theme', chosenTheme);
          localStorage.setItem('swr.language', chosenLanguage);
        },
        [theme, language] as const,
      );
      const check = async () => {
        expect(await layoutProblems(page)).toEqual([]);
        expect((await new AxeBuilder({ page }).analyze()).violations.map(({ id }) => id)).toEqual([]);
      };
      await page.goto('/simple');
      await expect(page).toHaveURL(/\/simple\/setup$/);
      await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
      await expect(title(page)).toHaveText(/Where are you|Onde você está/);
      await check();
      await page.getByRole('button', { name: /^(Skip|Pular)$/ }).click();
      await expect(page.locator('.sm-choice')).toHaveCount(2);
      await check();
    });

  test('a press on the map marks the place, and a drag only moves the map', async ({ page }) => {
    await page.goto('/simple/setup');
    const map = page.getByRole('application');
    await map.scrollIntoViewIfNeeded();
    const box = await map.boundingBox();
    if (box === null) throw new Error('no map');
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    const picture = map.locator('img');
    const before = await picture.getAttribute('style');
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 60, y + 20, { steps: 4 });
    await page.mouse.up();
    expect(await picture.getAttribute('style')).not.toBe(before);
    await expect(next(page)).toBeDisabled();
    await page.mouse.click(x, y);
    await expect(page.getByText(/^Point marked on the map/)).toBeVisible();
    await expect(next(page)).toBeEnabled();
  });

  test('ends with a reception, and continues where it stopped after a reload', async ({ page, request }) => {
    await page.goto('/simple');
    await page.getByLabel('Or type your city').fill('sao paulo');
    await page.getByRole('button', { name: 'São Paulo, Brazil' }).click();
    await next(page).click();
    await expect(page.locator('.sm-best b')).toHaveText('GOES-19');
    await expect(page.locator('.sm-refused .sm-why').first()).toHaveText('Not visible from your location');
    await page.reload();
    await expect(title(page)).toHaveText('Which satellite?');
    await expect(page.getByRole('radio', { name: /Best for your location/ })).toBeChecked();
    await next(page).click();
    await expect(page.getByText('Found and ready')).toBeVisible();
    await page.reload();
    await expect(title(page)).toHaveText('Your receiver');
    await expect(page.getByRole('switch', { name: /Bias-T/ })).not.toBeChecked();
    await next(page).click();
    await expect(page).toHaveURL(/\/simple\/antenna\/align/);
    const { settings } = (await (await request.get('/api/v1/config')).json()) as {
      settings: { antenna: unknown; images: unknown; pipelines: { instances: Record<string, unknown> } };
    };
    expect(settings.antenna).toMatchObject({ station: { latitude: -23.55, longitude: -46.63 } });
    expect(Object.values(settings.pipelines.instances)).toMatchObject([{ satellite: 'goes-19' }]);
    // Without the colour pictures the Images screen would stay empty for ever.
    expect(settings.images).toMatchObject({ enhancedProducts: true });
    // The questions are over.
    await page.goto('/simple/setup');
    await expect(page).toHaveURL(/\/simple$/);
  });
});
