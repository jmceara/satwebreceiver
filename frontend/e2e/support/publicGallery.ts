// SPDX-License-Identifier: GPL-3.0-or-later

import AxeBuilder from '@axe-core/playwright';
import { expect, type APIRequestContext, type Page } from '@playwright/test';

import { syntheticDataFunction, writeScanProduct } from './store';

interface Station {
  readonly dataDir: string;
  readonly url: string;
}

/** A rule of the station that draws one channel in gray, turned over, and makes an animation of its last two pictures. */
export function loopRule(name: string, channel: string): Record<string, unknown> {
  return { name, enabled: true, kind: 'enhanced', regions: ['FD'], channels: [channel], recipe: { type: 'chain', steps: [{ id: 'invert' }] }, animationFrames: 2 };
}

/** The two rules of the galleries of the tests: the station animates both and publishes one. */
export const RULES = { loop: loopRule('Synthetic loop', '13'), hidden: loopRule('Unpublished loop', '2') } as const;

/** How many scans `seedGallery` writes; each has two channels, and each rule makes one picture of its own channel. */
export const SCANS = 3;

/** The time of a scan, some hours ago: the gallery shows only what is recent. */
export function scanTime(index: number, now = Date.now()): string {
  return new Date(Math.floor(now / 3_600_000) * 3_600_000 - (SCANS + 1 - index) * 600_000).toISOString().replace('.000', '');
}

/** Asks the station to list again the files of its store, and waits until it has done it. */
export async function reindex(request: APIRequestContext, station: Station): Promise<void> {
  expect([202, 409]).toContain((await request.post('/api/v1/products/reindex', { headers: { Origin: station.url } })).status());
  await expect.poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state, { timeout: 30_000 }).toBe('finished');
}

/** How many products of a type a rule made. */
async function made(request: APIRequestContext, rule: string, type: string): Promise<number> {
  return ((await (await request.get(`/api/v1/products?rule=${rule}&type=${type}&limit=1`)).json()) as { total: number }).total;
}

/** Writes synthetic scans and waits for the station to make the pictures and the animation of each of `rules` from them. */
export async function seedGallery(request: APIRequestContext, station: Station, rules: readonly string[]): Promise<void> {
  for (let index = 0; index < SCANS; index += 1)
    for (const channel of ['2', '13'])
      writeScanProduct(station.dataDir, {
        name: `gallery-${channel}-${String(index)}.png`,
        channel,
        time: scanTime(index),
        width: 640,
        height: 640,
        seed: 1 + index,
        dataFunction: syntheticDataFunction(),
      });
  await reindex(request, station);
  for (const rule of rules) {
    const data = { from: scanTime(-1), to: scanTime(SCANS) };
    await expect.poll(async () => (await request.post(`/api/v1/images/enhanced-products/rules/${rule}/backfill`, { headers: { Origin: station.url }, data })).status(), { timeout: 30_000 }).toBe(202);
    await expect.poll(() => made(request, rule, 'enhanced'), { timeout: 60_000 }).toBe(SCANS);
    await expect.poll(() => made(request, rule, 'animation'), { timeout: 60_000 }).toBe(1);
  }
}

/** Asserts, in both themes, that the page does not scroll sideways and has no accessibility problem. */
export async function checkBothThemes(page: Page, what: string): Promise<void> {
  for (const theme of ['light', 'dark']) {
    await page.evaluate((value) => {
      document.documentElement.dataset['theme'] = value;
    }, theme);
    // The colours of the buttons change little by little: they are read when they have arrived.
    await page.evaluate(() => Promise.allSettled(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished)));
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), `${what}, ${theme}: sideways scroll`).toBeLessThanOrEqual(0);
    const { violations } = await new AxeBuilder({ page }).analyze();
    expect(violations.map((violation) => `${what}, ${theme} ${violation.id}: ${violation.nodes.map((node) => node.target.join(' ')).slice(0, 3).join(', ')}`)).toEqual([]);
  }
}
