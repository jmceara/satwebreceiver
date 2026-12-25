// SPDX-License-Identifier: GPL-3.0-or-later

import { appendFileSync } from 'node:fs';

import { test as base, expect, type BrowserContext, type Response } from '@playwright/test';

import { startServer, type RunningServer } from './support/server';

/** Codes of the answers of the request rate limit and of sign-in throttling (task 121). */
const LIMIT_CODES = ['api.rate_limited', 'api.sign_in_throttled'];

/**
 * Tests start from the real binary: `server` is started once per worker and `baseURL` points at it.
 *
 * Every test also checks that the interface was never refused by the request rate limit (task 121):
 * the default limits must let normal use of every module through. With `SWR_E2E_REQUEST_LOG` set to
 * a file, every request the page sends is appended to it (time in milliseconds, method, path), the
 * request profile the default limits are measured against (`docs/security/rate-limiting.md`).
 */
export const test = base.extend<
  { baseURL: string; rateLimitGuard: undefined; fullInterface: boolean; startMode: undefined },
  {
    server: RunningServer;
    serverConfig: Record<string, unknown> | undefined;
    serverFiles: Readonly<Record<string, Buffer>> | undefined;
    serverTag: string;
  }
>({
  /** Configuration file of the server's data directory; set with `test.use({ serverConfig })`. */
  serverConfig: [undefined, { option: true, scope: 'worker' }],
  /** Files written in the data directory before the server starts; set with `test.use({ serverFiles })`. */
  serverFiles: [undefined, { option: true, scope: 'worker' }],
  /**
   * A name that gives the spec file a server of its own, for the files that write a store or expect an empty
   * one: a worker is reused by the next file with the same options, and its server keeps what the files before
   * it stored. Set with `test.use({ serverTag: 'name' })`.
   */
  serverTag: ['', { option: true, scope: 'worker' }],
  server: [
    async ({ serverConfig, serverFiles, serverTag }, use) => {
      const server = await startServer(serverConfig, serverFiles, serverTag);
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
  /**
   * The browser starts in the Advanced mode, whose home is the dashboard. A new browser is in the Simple mode, whose home is
   * another (ADR-046). Set with `test.use({ fullInterface: true })`; a context of the test's own calls `startAdvanced`.
   */
  fullInterface: [false, { option: true }],
  startMode: [
    async ({ context, fullInterface }, use) => {
      if (fullInterface) await startAdvanced(context);
      await use(undefined);
    },
    { auto: true },
  ],
  rateLimitGuard: [
    async ({ context }, use, testInfo) => {
      const log = process.env['SWR_E2E_REQUEST_LOG'];
      const limited: Promise<string | null>[] = [];
      const onResponse = (response: Response) => {
        if (response.status() !== 429) return;
        limited.push(
          response
            .text()
            .then((text) => (LIMIT_CODES.some((code) => text.includes(`"${code}"`)) ? `${response.request().method()} ${response.url()}` : null))
            .catch(() => null),
        );
      };
      context.on('response', onResponse);
      if (log !== undefined && log !== '') {
        context.on('request', (request) => {
          const url = new URL(request.url());
          appendFileSync(log, `${String(Date.now())}\t${request.method()}\t${url.pathname}\t${testInfo.titlePath.join(' > ')}\n`);
        });
      }
      await use(undefined);
      context.off('response', onResponse);
      const refused = (await Promise.all(limited)).filter((entry) => entry !== null);
      expect(refused, 'requests refused by the rate limit with the default configuration').toEqual([]);
    },
    { auto: true },
  ],
});

/** A browser that has not chosen a mode yet starts in the Advanced one; a choice made later stays. */
export async function startAdvanced(context: BrowserContext): Promise<void> {
  await context.addInitScript(() => {
    if (window.localStorage.getItem('swr.interfaceMode') === null) window.localStorage.setItem('swr.interfaceMode', 'advanced');
  });
}

export { expect };
