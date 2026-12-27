// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';
import { BULLETINS, writeBulletins } from './support/textIndex';

/**
 * Text Search (tasks 379 and 401) against the real binary, its database filled with synthetic bulletins: a composite filter built by
 * hand and by keyboard, sort, columns, pages, export, a saved filter, the address, and the states of a refused and of a slow search.
 */
test.describe.configure({ mode: 'serial' });
test.use({ fullInterface: true, serverTag: 'text-search', serverConfig: { schemaVersion: 1, storage: { textIndexEnabled: true } } });

const total = (page: Page) => page.locator('.ts-count');
const heads = (page: Page) => page.locator('.ts-count ~ * thead th');

async function open(page: Page, search = '') {
  await page.goto(`/text-search${search}`);
  await expect(page.getByRole('heading', { level: 1, name: 'Text Search' })).toBeVisible();
}

test('says that nothing was received before the first bulletin', async ({ page }) => {
  await open(page);
  await expect(page.getByText(/^No .* received yet$/)).toBeVisible();
});

test('a filter of two groups finds exactly what it describes, sorted, in pages, exported and in the address', async ({ page, server }) => {
  test.setTimeout(90_000);
  writeBulletins(server.dataDir);
  // The station reads the last identifier of the database when it starts.
  await server.restart();
  await open(page);
  await expect(total(page)).toContainText(String(BULLETINS));

  // Class is alert, and the office is KNHC or KMIA: n = 0 (mod 3) and n = 1 or 2 (mod 4), 20 of the 120.
  const root = page.getByRole('group', { name: 'Filter', exact: true });
  await root.getByRole('button', { name: 'Add a condition' }).click();
  const condition = root.getByRole('group', { name: 'Condition 1' }).first();
  await condition.getByLabel('Field').selectOption({ label: 'Class' });
  await condition.getByLabel('Operator').selectOption({ label: 'is' });
  await condition.getByLabel('Value').fill('alert');
  await root.getByRole('button', { name: 'Add a group' }).click();
  const group = root.getByRole('group', { name: 'Group at level 2' });
  await expect(group.getByLabel('A record matches when')).toHaveValue('or');
  // The second group is written with the keyboard only.
  for (const [n, office] of [
    [1, 'KNHC'],
    [2, 'KMIA'],
  ] as const) {
    await group.getByRole('button', { name: 'Add a condition' }).focus();
    await page.keyboard.press('Enter');
    const row = group.getByRole('group', { name: `Condition ${String(n)}` });
    await row.getByLabel('Field').focus();
    await page.keyboard.type('Office');
    await expect(row.getByLabel('Field')).toHaveValue('office');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Home');
    await expect(row.getByLabel('Operator')).toHaveValue('equals');
    await page.keyboard.press('Tab');
    await page.keyboard.type(office);
  }
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(total(page)).toContainText(/^20 /);

  // The same search from its address alone.
  const address = page.url();
  await page.reload();
  await expect(total(page)).toContainText(/^20 /);
  await expect(root.getByRole('group', { name: 'Group at level 2' }).getByLabel('Value').last()).toHaveValue('KMIA');

  const exported = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Download CSV' }).click();
  const file = readFileSync(await (await exported).path(), 'utf8');
  expect(file.match(/SYNTHETIC TEST BULLETIN/g)).toHaveLength(20);
  expect(file).not.toContain('KWNO');

  await page.getByRole('button', { name: 'Save as' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Name').fill('Alerts of two offices');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/Saved the filter/)).toBeVisible();
  await page.getByRole('button', { name: 'Clear all' }).click();
  await expect(total(page)).toContainText(String(BULLETINS));
  await page.getByLabel('Choose a saved filter').or(page.getByRole('combobox', { name: 'Saved filters' })).first().selectOption({ label: 'Alerts of two offices' });
  await expect(total(page)).toContainText(/^20 /);
  expect(new URL(address).searchParams.size).toBeGreaterThan(0);
});

test('sorts by a column, hides one, goes through the pages and opens a record', async ({ page }) => {
  await open(page);
  await expect(total(page)).toContainText(String(BULLETINS));
  const size = page.getByRole('columnheader', { name: /Size/ });
  if ((await size.count()) === 0) {
    await page.getByRole('button', { name: /^Columns/ }).click();
    await page.getByRole('checkbox', { name: 'Size (bytes)' }).click();
    await page.getByRole('button', { name: /^Columns/ }).click();
  }
  await size.getByRole('button').click();
  await expect(size).toHaveAttribute('aria-sort', /ascending|descending/);
  const before = await heads(page).count();
  await page.getByRole('button', { name: /^Columns/ }).click();
  await page.getByRole('checkbox', { name: 'Size (bytes)' }).click();
  await expect(page.getByRole('checkbox', { name: 'Size (bytes)' })).toBeFocused();
  await page.getByRole('button', { name: /^Columns/ }).click();
  await expect(heads(page)).toHaveCount(before - 1);
  const rows = page.locator('tbody tr');
  const first = await rows.first().textContent();
  await page.getByRole('button', { name: /next/i }).first().click();
  await expect(rows.first()).not.toHaveText(first ?? '');
  await page.goBack();
  await expect(rows.first()).toHaveText(first ?? '');
  await rows.first().getByRole('button').first().click();
  await expect(page.getByRole('dialog').getByText(/SYNTHETIC TEST BULLETIN/).first()).toBeVisible();
});

test('says why a search was refused and when it took too long, and keeps the filter', async ({ page }) => {
  await open(page, '?page=1');
  await expect(total(page)).toBeVisible();
  const root = page.getByRole('group', { name: 'Filter', exact: true });
  await root.getByRole('button', { name: 'Add a condition' }).click();
  await root.getByLabel('Field').selectOption({ label: 'Size (bytes)' });
  await root.getByLabel('Value').fill('many');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(root.locator('.field-error')).toBeVisible();
  await expect(root.getByLabel('Value')).toHaveValue('many');

  // A search that takes 5 s cannot be made with a small database: the answer of the station to it is given to the page.
  await page.route('**/api/v1/text-search/query', (route) =>
    route.fulfill({ status: 429, json: { error: { code: 'textsearch.query_timeout', class: 'resource_limit_exceeded', message: 'The search took too long and was cancelled. Narrow the filter.', requestId: 'e2e' } } }),
  );
  await root.getByLabel('Value').fill('150');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page.getByText('The search took too long and was cancelled. Narrow the filter.')).toBeVisible();
  await page.unroute('**/api/v1/text-search/query');
  await page.getByRole('button', { name: 'Try again' }).first().click();
  await expect(total(page)).toBeVisible();
});

for (const language of ['en', 'pt-BR'] as const) {
  test(`fits the phone, the tablet and the computer in both themes, in ${language}`, async ({ page }) => {
    test.setTimeout(90_000);
    await page.addInitScript((value) => {
      localStorage.setItem('swr.language', value);
    }, language);
    await page.goto('/text-search');
    await expect(total(page)).toBeVisible();
    await page.locator('.ts-root > .ts-group-actions button').last().click();
    await page.locator('.ts-root .ts-group .ts-group-actions button').first().click();
    for (const width of [360, 820, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      for (const theme of ['light', 'dark']) {
        await page.evaluate((value) => {
          document.documentElement.dataset['theme'] = value;
        }, theme);
        // The colours change over a short time: the contrast is read once they have arrived.
        await page.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => null))));
        expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), `${String(width)} ${theme}: sideways scroll`).toBeLessThanOrEqual(0);
        const { violations } = await new AxeBuilder({ page }).analyze();
        expect(violations.map((violation) => `${String(width)} ${theme} ${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).slice(0, 3).join(', ')}`)).toEqual([]);
      }
      await page.screenshot({ path: test.info().outputPath(`text-search-${language}-${String(width)}.png`), fullPage: true });
    }
  });
}
