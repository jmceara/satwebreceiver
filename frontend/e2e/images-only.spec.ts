// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * Images-only reception (task 255) against the real binary: a fresh configuration stores images
 * only; the Simple mode shows one switch, *Keep only images*, with its sentence; the Advanced mode
 * shows the list of kinds, locked while the switch is on; what is saved is what the server reads.
 * The old option (`plugins.goesHritStoreLritFiles`) off decides the choices the file does not give.
 */

// Its own server: the file holds the old option off and no choice of kinds.
test.use({ serverConfig: { schemaVersion: 1, plugins: { goesHritStoreLritFiles: false } } });

interface Stored {
  settings: { storage: Record<string, unknown> };
}

const storage = async (page: Page) => ((await (await page.request.get('/api/v1/config')).json()) as Stored).settings.storage;

/** A switch as a person uses it: a click on its label (the knob covers the native checkbox). */
const flip = (page: Page, name: string) => page.locator('label.switch', { hasText: name }).click();

test('Keep only images is on by default, one switch in the Simple mode, the kinds in the Advanced', async ({ page }) => {
  const initial = await storage(page);
  expect(initial['keepOnlyImages']).toBe(true);
  // The old option off decided the kinds the file does not give.
  expect(initial).toMatchObject({ keepOriginalImageFiles: false, keepDcsFiles: false, keepOtherFiles: false, keepEmwinText: true });

  await page.goto('/configuration?section=storage');
  const keep = page.getByRole('switch', { name: 'Keep only images' });
  await expect(keep).toBeChecked();
  await expect(page.getByText(/Already stored files are not deleted/)).toBeVisible();
  await expect(page.getByRole('group', { name: 'Kinds to store' })).toHaveCount(0);
  await expect(page.getByText('7 more options of this section are shown in the Advanced mode (Configuration, Interface).')).toBeVisible();

  // The Advanced mode: the list, locked while the switch is on.
  await page.evaluate(() => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
  await page.reload();
  const list = page.getByRole('group', { name: 'Kinds to store' });
  await expect(list).toBeVisible();
  await expect(list.getByRole('checkbox', { name: 'Satellite images (always stored)' })).toBeDisabled();
  await expect(list.getByRole('checkbox', { name: /^EMWIN text/ })).toBeDisabled();

  await flip(page, 'Keep only images');
  await expect(list.getByRole('checkbox', { name: /^EMWIN text/ })).toBeEnabled();
  await expect(list.getByRole('checkbox', { name: /^DCS files/ })).not.toBeChecked();
  await list.getByRole('checkbox', { name: /^EMWIN graphics/ }).uncheck();
  await list.getByRole('checkbox', { name: /^DCS files/ }).check();
  await page.getByRole('button', { name: 'Save' }).click();
  await expect.poll(async () => (await storage(page))['keepOnlyImages']).toBe(false);
  expect(await storage(page)).toMatchObject({
    keepOnlyImages: false,
    keepEmwinGraphics: false,
    keepDcsFiles: true,
    keepEmwinText: true,
    keepOriginalImageFiles: false,
  });

  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations).toEqual([]);

  // Back to images only from the Simple mode.
  await page.evaluate(() => {
    window.localStorage.setItem('swr.interfaceMode', 'simple');
  });
  await page.reload();
  await flip(page, 'Keep only images');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect.poll(async () => (await storage(page))['keepOnlyImages']).toBe(true);
  // The hidden choices were kept as they were.
  expect(await storage(page)).toMatchObject({ keepEmwinGraphics: false, keepDcsFiles: true });
});
