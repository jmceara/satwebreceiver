// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';

import { expect, test } from './fixtures';

test.use({ fullInterface: true });

interface SystemInfoBody {
  version: string;
  state: { state: string };
}

/**
 * The old General information block is the `metric-table` widget `general`; the default dashboard (style D) does not show it, so
 * these tests give the browser a stored layout that does (the copy of the preferences kept by a person who is not signed in).
 */
test.beforeEach(async ({ page }) => {
  const document = {
    schemaVersion: 1,
    dashboards: {
      'widgets-story': {
        pages: {
          main: {
            widgets: [{ id: 'general', type: 'metric-table', version: 1, options: { group: 'general' } }],
            grids: { pc: [{ id: 'general', x: 0, y: 0, w: 12, h: 7 }], tablet: null, phone: null },
          },
        },
      },
    },
  };
  await page.addInitScript((copy) => {
    window.localStorage.setItem('swr.uiPreferences', JSON.stringify(copy));
  }, { user: null, revision: null, document, defaults: null, pending: [], legacyTheme: null, effective: { theme: 'light', dashboardStyle: 'widgets-story', density: null, menuVariant: 'story' } });
});

test.describe('Dashboard served by the real binary', () => {
  test('shows the software version reported by the API', async ({ page, request }) => {
    const response = await request.get('/api/v1/system/info');
    expect(response.ok()).toBe(true);
    const info = (await response.json()) as SystemInfoBody;

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
    const versionTile = page.locator('.stat', { hasText: 'Software version' });
    await expect(versionTile).toContainText(info.version);
    await expect(page.locator('.stat', { hasText: 'System state' })).toContainText(info.state.state);
    // Every block of the Dashboard has real data or says what is missing; none is a placeholder.
    await expect(page.getByText('Not Implemented')).toHaveCount(0);
    await expect(page.getByRole('navigation', { name: 'Main menu' }).getByRole('link', { name: 'Home' })).toHaveAttribute('aria-current', 'page');
  });

  test('reaches the connected state through the WebSocket', async ({ page }) => {
    await page.goto('/');
    await expect(page.getByRole('status', { name: 'Connection to the application' })).toContainText('Connected');
  });

  test('advances the uptime between updates', async ({ page }) => {
    await page.goto('/');
    const uptime = page.locator('.stat', { hasText: 'Uptime' }).locator('.value-number');
    await expect(uptime).toHaveText(/\d{2}:\d{2}:\d{2}/);
    const first = await uptime.textContent();
    await expect(uptime).not.toHaveText(first ?? '', { timeout: 5_000 });
  });

  test('switches to Brazilian Portuguese', async ({ page }) => {
    await page.goto('/');
    await page.locator('.menu-user').click();
    await page.getByLabel('Language').selectOption('pt-BR');
    await page.keyboard.press('Escape');
    await expect(page.locator('.stat', { hasText: 'Versão do software' })).toBeVisible();
    await expect(page.getByRole('heading', { level: 2, name: 'Informações gerais' })).toBeVisible();
    await expect(page.getByText('Estado do sistema')).toBeVisible();
  });

  for (const theme of ['light', 'dark'] as const) {
    test(`has no accessibility violations in the ${theme} theme`, async ({ page }) => {
      await page.addInitScript((value) => {
        window.localStorage.setItem('swr.theme', value);
      }, theme);
      await page.goto('/');
      await expect(page.locator('.stat', { hasText: 'Software version' })).toBeVisible();
      await expect(page.getByRole('status', { name: 'Connection to the application' })).toContainText('Connected');
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations).toEqual([]);
    });
  }
});
