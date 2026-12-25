// SPDX-License-Identifier: GPL-3.0-or-later

import { MODULES } from '../src/app/modules';
import { expect, test } from './fixtures';

// The dashboard is at `/` in the Advanced mode only.
test.use({ fullInterface: true });

/**
 * The content security policy against the real embedded interface (task 119): every route of the
 * module registry opens under the policy the server sends, with no violation reported by the browser
 * (`securitypolicyviolation` events and console errors). The policy is never weakened to make a screen
 * work: a violation is fixed in the screen. The list of routes comes from the registry, so a module
 * added later is checked without changing this file.
 */
declare global {
  interface Window {
    __cspViolations?: string[];
  }
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    window.__cspViolations = [];
    document.addEventListener('securitypolicyviolation', (event) => {
      window.__cspViolations?.push(`${event.effectiveDirective} ${event.blockedURI}`);
    });
  });
});

test('the server sends the documented policy', async ({ request }) => {
  const response = await request.get('/');
  const policy = response.headers()['content-security-policy'] ?? '';
  expect(policy).toContain("script-src 'self'");
  expect(policy).not.toContain('unsafe');
});

test('the Simple mode, what a new viewer opens, runs under the content security policy', async ({ page }) => {
  await page.addInitScript(() => {
    window.localStorage.setItem('swr.interfaceMode', 'simple');
  });
  for (const path of ['/', '/simple/settings', '/simple/antenna/align']) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible();
    await page.waitForLoadState('networkidle').catch(() => undefined);
    expect(await page.evaluate(() => window.__cspViolations ?? []), path).toEqual([]);
  }
});

for (const module of MODULES) {
  test(`${module.path} runs under the content security policy`, async ({ page }) => {
    const consoleViolations: string[] = [];
    page.on('console', (message) => {
      if (message.type() === 'error' && /Content Security Policy|Refused to/i.test(message.text())) {
        consoleViolations.push(message.text());
      }
    });
    await page.goto(module.path);
    await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible();
    // Charts, the spectrum canvas, fonts and the WebSocket start after the first paint.
    await page.waitForLoadState('networkidle').catch(() => undefined);
    await expect(page.getByRole('status', { name: 'Connection to the application' })).toContainText('Connected');
    const violations = await page.evaluate(() => window.__cspViolations ?? []);
    expect(violations, module.path).toEqual([]);
    expect(consoleViolations, module.path).toEqual([]);
  });
}
