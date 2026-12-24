// SPDX-License-Identifier: GPL-3.0-or-later

import { readFile } from 'node:fs/promises';

import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

/**
 * Logs served by the real binary (task 156): the live stream, the history read from the log files,
 * the export and the diagnostic bundle. The entries are written by the interface's own error
 * report, so the whole path (intake, logger, writer, stream, files, query) is the real one.
 */
test.describe('Logs served by the real binary', () => {
  let counter = 0;

  /** Reports an error of the interface and returns its marker. */
  async function report(page: Page, baseURL: string): Promise<string> {
    counter += 1;
    const marker = `e2e-marker-${String(Date.now())}-${String(counter)}`;
    const answer = await page.request.post('/api/v1/logs/frontend', {
      headers: { Origin: baseURL },
      data: { level: 'error', message: `${marker} render failed`, component: 'LogsSpec', url: '/logs?token=abc#x' },
    });
    expect(answer.status()).toBe(204);
    return marker;
  }

  test('follows the log live, finds it in the history, exports it and builds the bundle', async ({ page, baseURL }) => {
    await page.goto('/logs');
    await expect(page.getByRole('heading', { level: 1, name: 'Logs' })).toBeVisible();
    await expect(page.getByRole('tab', { name: 'Live' })).toHaveAttribute('aria-selected', 'true');
    await expect(page.getByText('Waiting for entries')).toBeVisible();

    const marker = await report(page, baseURL);
    const live = page.getByRole('table', { name: 'Live log entries, newest first' });
    await expect(live.getByText(`${marker} render failed`)).toBeVisible({ timeout: 15_000 });
    await expect(live.getByRole('row').filter({ hasText: marker })).toContainText('Frontend');
    await live.getByRole('button', { name: new RegExp(`${marker}.*Show the details`) }).click();
    await expect(live.getByText('LogsSpec')).toBeVisible();
    // The address was reported without its query: no token reaches the log.
    await expect(live.getByText('abc')).toHaveCount(0);

    await page.getByRole('tab', { name: 'History' }).click();
    await page.getByLabel('Search').fill(marker);
    const history = page.getByRole('table', { name: 'Log history, newest first' });
    await expect(history.getByText(`${marker} render failed`)).toBeVisible({ timeout: 15_000 });
    await expect(page.getByText('1 entry matches')).toBeVisible();

    const [exported] = await Promise.all([page.waitForEvent('download'), page.getByRole('link', { name: 'Export as text' }).click()]);
    expect(exported.suggestedFilename()).toMatch(/^satwebreceiver-logs-.*\.log$/);
    const text = await readFile(await exported.path(), 'utf8');
    expect(text).toContain(`${marker} render failed`);
    expect(text).toContain('ERROR [Frontend]');

    const [bundle] = await Promise.all([page.waitForEvent('download'), page.getByRole('link', { name: 'Diagnostic bundle' }).click()]);
    expect(bundle.suggestedFilename()).toMatch(/^satwebreceiver-diagnostics-.*\.tar$/);
    const archive = await readFile(await bundle.path());
    expect(archive.length).toBeGreaterThan(1024);
    for (const name of ['README.txt', 'info.json', 'config.json', 'logs.jsonl']) {
      expect(archive.includes(Buffer.from(name))).toBe(true);
    }
    expect(archive.includes(Buffer.from('token=abc'))).toBe(false);
  });

  test('is usable in Brazilian Portuguese and on a phone without horizontal scroll', async ({ page, baseURL }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('swr.language', 'pt-BR');
    });
    await page.setViewportSize({ width: 360, height: 800 });
    await page.goto('/logs');
    await expect(page.getByRole('heading', { level: 1, name: 'Logs' })).toBeVisible();
    await expect(page.getByRole('tab', { name: 'Ao vivo' })).toBeVisible();
    await expect(page.getByText('Aguardando entradas')).toBeVisible();

    const marker = await report(page, baseURL);
    const live = page.getByRole('table', { name: 'Entradas do registro ao vivo, as mais novas primeiro' });
    await expect(live.getByText(`${marker} render failed`)).toBeVisible({ timeout: 15_000 });
    await expect(live.getByText('Erro')).toBeVisible();

    await page.getByRole('tab', { name: 'Histórico' }).click();
    await expect(page.getByRole('link', { name: 'Pacote de diagnóstico' })).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
  });
});
