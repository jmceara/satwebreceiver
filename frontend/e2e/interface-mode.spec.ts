// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * The interface mode (task 254, ADR-026) against the real binary: a fresh browser is in the Simple
 * mode, the only switch is in Configuration → General (task 261), the choice survives a reload, an advanced
 * screen opens from its address under a banner, and both modes pass the accessibility scan in both
 * themes and fit a 360 px screen.
 */

const menu = (page: Page) => page.getByRole('navigation', { name: 'Main menu' });
/** The switch as a person uses it: a click on its label (the knob covers the native checkbox). */
const toggleMode = (page: Page) => page.locator('label.switch', { hasText: 'Advanced mode' }).click();
const sections = (page: Page) => page.getByRole('navigation', { name: 'Configuration sections' }).getByRole('button');

/** Processing, Database, Monitoring and Satellite support have advanced options only (owner correction 2026-12-24). */
const SIMPLE_SECTIONS = ['General', 'Network', 'Interface', 'Security', 'Reception', 'SDR', 'Satellites', 'Antenna', 'Storage', 'Images'];

test('a fresh browser opens in the Simple mode, and the switch in Configuration → General survives a reload', async ({ page }) => {
  await page.goto('/configuration');
  await expect(page.getByRole('heading', { level: 2, name: 'General' })).toBeVisible();
  await expect(sections(page)).toHaveText(SIMPLE_SECTIONS);
  await expect(menu(page).getByRole('link', { name: 'Spectrum' })).toHaveCount(0);
  // Task 263: the Reception group holds Antenna Alignment only in the Simple mode.
  await expect(menu(page).getByRole('button', { name: 'Reception' })).toHaveAttribute('aria-expanded', 'true');
  await expect(menu(page).getByRole('link', { name: 'Antenna alignment' })).toBeVisible();
  await expect(menu(page).getByRole('link', { name: 'Receivers' })).toHaveCount(0);

  const toggle = page.getByRole('switch', { name: 'Advanced mode' });
  await expect(toggle).not.toBeChecked();
  // The Reception section has no switch of its own any more.
  await page.getByRole('navigation', { name: 'Configuration sections' }).getByRole('button', { name: 'Reception', exact: true }).click();
  await expect(page.getByRole('heading', { name: '1. Receiver' })).toBeVisible();
  await expect(page.getByRole('switch', { name: 'Advanced mode' })).toHaveCount(0);

  await page.getByRole('button', { name: 'General', exact: true }).click();
  await toggleMode(page);
  await expect(page.getByRole('switch', { name: 'Advanced mode' })).toBeChecked();
  // The Advanced mode lists every section.
  await expect(sections(page)).toHaveCount(14);
  await expect(menu(page).getByRole('button', { name: 'Reception' })).toBeVisible();

  await page.reload();
  // The Advanced mode opens the page on its first section, General; the choice is kept.
  await expect(sections(page)).toHaveCount(14);
  await page.getByRole('button', { name: 'General', exact: true }).click();
  await expect(page.getByRole('switch', { name: 'Advanced mode' })).toBeChecked();
  expect(await page.evaluate(() => window.localStorage.getItem('swr.interfaceMode'))).toBe('advanced');

  // Back in the Simple mode, its own screens open (ADR-046); this page is still at its address.
  await toggleMode(page);
  await expect(page).toHaveURL(/\/simple/);
  await page.goto('/configuration');
  await expect(page.getByRole('switch', { name: 'Advanced mode' })).not.toBeChecked();
  await expect(sections(page)).toHaveText(SIMPLE_SECTIONS);
});

test('the address of an advanced section opens it in the Simple mode under the banner (owner correction 2026-12-24)', async ({ page }) => {
  for (const [id, name] of [
    ['processing', 'Processing'],
    ['database', 'Database'],
    ['monitoring', 'Monitoring'],
    ['plugins', 'Satellite support'],
  ] as const) {
    await page.goto(`/configuration?section=${id}`);
    await expect(page.getByRole('heading', { level: 2, name })).toBeVisible();
    await expect(page.getByText('Advanced screen')).toBeVisible();
    await expect(sections(page)).toHaveCount(SIMPLE_SECTIONS.length + 1);
    await expect(page.getByRole('button', { name: 'Save', exact: true }).first()).toBeVisible();
  }
  await page.goto('/configuration?section=monitoring');
  await expect(page.getByRole('region', { name: 'Metrics history' })).toBeVisible();
  await page.getByRole('button', { name: 'Turn on Advanced mode' }).click();
  await expect(sections(page)).toHaveCount(14);
  await expect(page.getByRole('heading', { level: 2, name: 'Monitoring' })).toBeVisible();
});

test('a browser that chose the advanced reception setup of task 234 keeps the Advanced mode', async ({ page }) => {
  await page.addInitScript(() => {
    if (window.sessionStorage.getItem('seeded') === null) {
      window.sessionStorage.setItem('seeded', 'yes');
      window.localStorage.setItem('swr.receptionMode', 'advanced');
    }
  });
  await page.goto('/configuration?section=general');
  await expect(page.getByRole('switch', { name: 'Advanced mode' })).toBeChecked();
  expect(await page.evaluate(() => [window.localStorage.getItem('swr.interfaceMode'), window.localStorage.getItem('swr.receptionMode')])).toEqual([
    'advanced',
    null,
  ]);
});

test('an advanced screen opens from its address under the banner, which turns the mode on', async ({ page }) => {
  await page.goto('/spectrum-analyzer');
  await expect(page.getByRole('heading', { level: 1, name: 'Spectrum Analyzer' })).toBeVisible();
  await expect(page).toHaveURL(/\/spectrum-analyzer$/);
  await expect(page.getByText('Advanced screen')).toBeVisible();
  await page.getByRole('button', { name: 'Turn on Advanced mode' }).click();
  await expect(page.getByText('Advanced screen')).toHaveCount(0);
  await expect(menu(page).getByRole('link', { name: 'Spectrum' })).toHaveAttribute('aria-current', 'page');
});

test('Antenna Alignment opens in the Simple mode without the banner, on every page (task 263)', async ({ page }) => {
  await page.goto('/antenna-alignment');
  await expect(page.getByRole('heading', { level: 1, name: 'Antenna Alignment' })).toBeVisible();
  await expect(menu(page).getByRole('link', { name: 'Antenna alignment' })).toHaveAttribute('aria-current', 'page');
  const pages = page.getByRole('tablist', { name: 'Antenna alignment pages' });
  const names = await pages.getByRole('tab').allTextContents();
  expect(names.length).toBeGreaterThan(1);
  // The tabs of the module only: a page may have tabs of its own (the sections of a satellite, task 341).
  for (const name of names) {
    await pages.getByRole('tab', { name, exact: true }).click();
    await expect(pages.getByRole('tab', { name, exact: true })).toHaveAttribute('aria-selected', 'true');
    await expect(page.getByText('Advanced screen'), name).toHaveCount(0);
  }
  expect(await page.evaluate(() => window.localStorage.getItem('swr.interfaceMode'))).not.toBe('advanced');
});

for (const mode of ['simple', 'advanced'] as const) {
  for (const theme of ['light', 'dark'] as const) {
    test(`has no accessibility violation in the ${mode} mode, ${theme} theme`, async ({ page }) => {
      await page.addInitScript(
        ([chosenMode, chosenTheme]) => {
          window.localStorage.setItem('swr.interfaceMode', chosenMode);
          window.localStorage.setItem('swr.theme', chosenTheme);
        },
        [mode, theme] as const,
      );
      for (const path of ['/configuration?section=interface', '/configuration?section=storage', '/logs']) {
        await page.goto(path);
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
        await expect(page.getByRole('status', { name: 'Connection to the application' })).toContainText('Connected');
        const results = await new AxeBuilder({ page }).analyze();
        expect(results.violations, path).toEqual([]);
      }
    });
  }

  test(`fits a 360 px screen in the ${mode} mode`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 740 });
    await page.addInitScript((chosenMode) => {
      window.localStorage.setItem('swr.interfaceMode', chosenMode);
    }, mode);
    for (const path of ['/configuration?section=interface', '/configuration?section=storage', '/spectrum-analyzer']) {
      await page.goto(path);
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(overflow, path).toBeLessThanOrEqual(0);
    }
  });
}

test('the Configuration navigation lists no section that only points elsewhere, at three widths (owner correction 2026-12-24)', async ({ page }) => {
  for (const mode of ['simple', 'advanced']) {
    await page.addInitScript((chosenMode) => {
      window.localStorage.setItem('swr.interfaceMode', chosenMode);
    }, mode);
    for (const [width, height] of [[1440, 900], [820, 1100], [390, 844]] as const) {
      await page.setViewportSize({ width, height });
      // The old addresses of the removed sections open the first section, not an empty page.
      for (const old of ['pipelines', 'alerts']) {
        await page.goto(`/configuration?section=${old}`);
        await expect(page.getByRole('heading', { level: 2, name: 'General' })).toBeVisible();
        await expect(sections(page).filter({ hasText: /^(Pipelines|Alerts|Plugins)$/ })).toHaveCount(0);
        await expect(page.getByText(/not edited here any more/)).toHaveCount(0);
      }
      await page.screenshot({ path: `test-results/config-nav-${mode}-${String(width)}.png` });
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations, `${mode} ${String(width)}`).toEqual([]);
    }
  }
});
