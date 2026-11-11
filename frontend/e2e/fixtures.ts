// SPDX-License-Identifier: GPL-3.0-or-later

import { test as base, expect } from '@playwright/test';

import { startServer, type RunningServer } from './support/server';

/**
 * Tests start from the real binary: `server` is started once per worker and `baseURL` points at it.
 */
export const test = base.extend<{ baseURL: string }, { server: RunningServer }>({
  server: [
    async ({}, use) => {
      const server = await startServer();
      try {
        await use(server);
      } finally {
        await server.stop();
      }
    },
    { scope: 'worker', timeout: 60_000 },
  ],
  baseURL: async ({ server }, use) => {
    await use(server.url);
  },
});

export { expect };
