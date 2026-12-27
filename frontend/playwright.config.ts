// SPDX-License-Identifier: GPL-3.0-or-later

import { defineConfig, devices } from '@playwright/test';

/**
 * End-to-end tests (docs/development/testing.md#end-to-end-tests). Each worker starts the real
 * application binary on a free local port with a temporary data directory (`e2e/support/server.ts`);
 * no API is mocked. Browser engine: Chromium installed by `npx playwright install chromium`, or an
 * installed browser selected with `SWR_E2E_CHANNEL` (for example `msedge` or `chrome`).
 */
const channel = process.env['SWR_E2E_CHANNEL'];

export default defineConfig({
  testDir: './e2e',
  timeout: 30_000,
  expect: { timeout: 10_000 },
  // One application instance per worker; the tests are independent of each other.
  fullyParallel: false,
  workers: 1,
  forbidOnly: process.env['CI'] !== undefined,
  // A build server is slower and less even than a developer's computer: a test that fails there is run once more, and the
  // report says it was flaky. It is still a defect to be fixed (docs/development/testing.md#end-to-end-tests).
  retries: process.env['CI'] === undefined ? 0 : 1,
  reporter: process.env['CI'] === undefined ? 'list' : [['list'], ['html', { open: 'never' }]],
  outputDir: 'test-results',
  use: {
    trace: 'retain-on-failure',
    // The interface is served on the loopback address only.
    ...(channel === undefined || channel === '' ? {} : { channel }),
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'], ...(channel === undefined || channel === '' ? {} : { channel }) } }],
});
