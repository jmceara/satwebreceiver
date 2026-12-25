// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, type APIRequestContext } from '@playwright/test';

import { writeFullDiskScan } from './store';

/** How many colour pictures the station made, 20 at most. */
export async function colouredPictures(request: APIRequestContext): Promise<number> {
  return ((await (await request.get('/api/v1/products?rule=usrg-geocolor&type=enhanced&limit=20')).json()) as { items: unknown[] }).items.length;
}

/** Puts the two parts of each scan in the store, in order of time, and waits for the station to make its colour pictures. */
export async function makeColouredScans(request: APIRequestContext, server: { dataDir: string; url: string }, times: readonly string[]): Promise<void> {
  const [first, last] = [times[0], times.at(-1)];
  if (first === undefined || last === undefined) return;
  const before = await colouredPictures(request);
  for (const time of times) writeFullDiskScan(server.dataDir, time);
  const headers = { Origin: server.url };
  const files = async () => ((await (await request.get('/api/v1/products?type=image-abi&limit=1')).json()) as { total: number }).total;
  const had = await files();
  expect([202, 409]).toContain((await request.post('/api/v1/products/reindex', { headers })).status());
  await expect.poll(files, { timeout: 30_000 }).toBe(had + 2 * times.length);
  // The rules work by themselves on what is received; files that were put there are asked for.
  const to = new Date(Date.parse(last) + 60_000).toISOString();
  const asked = await request.post('/api/v1/images/enhanced-products/rules/usrg-geocolor/backfill', { headers, data: { from: first, to } });
  expect(asked.ok(), await asked.text()).toBe(true);
  await expect.poll(() => colouredPictures(request), { timeout: 100_000 }).toBe(before + times.length);
}
