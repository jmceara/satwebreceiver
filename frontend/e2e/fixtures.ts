// SPDX-License-Identifier: GPL-3.0-or-later

import { test as base, expect } from '@playwright/test';

import { startServer, type RunningServer } from './support/server';

/**
 * Tests start from the real binary: `server` is started once per worker and `baseURL` points at it.
 */
export const test = base.extend<
  { baseURL: string },
  {
    server: RunningServer;
    serverConfig: Record<string, unknown> | undefined;
    serverFiles: Readonly<Record<string, Buffer>> | undefined;
  }
>({
  /** Configuration file of the server's data directory; set with `test.use({ serverConfig })`. */
  serverConfig: [undefined, { option: true, scope: 'worker' }],
  /** Files written in the data directory before the server starts; set with `test.use({ serverFiles })`. */
  serverFiles: [undefined, { option: true, scope: 'worker' }],
  server: [
    async ({ serverConfig, serverFiles }, use) => {
      const server = await startServer(serverConfig, serverFiles);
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
