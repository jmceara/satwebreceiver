// SPDX-License-Identifier: GPL-3.0-or-later

import type { APIRequestContext } from '@playwright/test';

import { expect, test } from './fixtures';
import { writeFixtureStore } from './support/store';

// A server of its own: these tests write a store or expect an empty one, and a server keeps what the files before it stored.
test.use({ serverTag: 'animation-compositions' });

test.describe.configure({ mode: 'serial' });

async function reindex(request: APIRequestContext, origin: string): Promise<void> {
  const started = await request.post('/api/v1/products/reindex', { headers: { Origin: origin } });
  expect([202, 409]).toContain(started.status());
  await expect
    .poll(async () => ((await (await request.get('/api/v1/products/reindex')).json()) as { state: string }).state)
    .toBe('finished');
}

interface Job {
  id: string;
  state: string;
  framesTotal: number;
  framesDone: number;
  productId: string | null;
  error: { code: string; message: string } | null;
}

const LINE = { satellite: 'goes-19', productType: 'image-abi', channel: 'C13', region: 'Full Disk' };
const RANGE = { from: '2026-11-14T12:00:00Z', to: '2026-11-14T13:00:00Z' };

async function finished(request: APIRequestContext, origin: string, body: unknown): Promise<Job> {
  const created = await request.post('/api/v1/animations/compositions', { headers: { Origin: origin }, data: body });
  expect(created.status()).toBe(202);
  const { id } = (await created.json()) as Job;
  let job: Job | undefined;
  await expect
    .poll(
      async () => {
        job = (await (await request.get(`/api/v1/animations/exports/${id}`)).json()) as Job;
        return job.state;
      },
      { timeout: 60_000 },
    )
    .toMatch(/done|failed|cancelled/);
  return job as Job;
}

test.describe('Comparison animations served by the real binary', () => {
  test('makes a two-panel animation and a transition from the fixture store, and says what it cannot make', async ({
    request,
    server,
  }) => {
    writeFixtureStore(server.dataDir);
    await reindex(request, server.url);

    // The same product line on both sides: every frame matches itself, so no panel is a gap.
    const panels = await finished(request, server.url, {
      kind: 'panels',
      range: RANGE,
      lines: [LINE, LINE],
      layout: 'side',
      fps: 8,
      maxSide: 512,
    });
    expect(panels.state).toBe('done');
    expect(panels.framesTotal).toBe(30);
    const file = await request.get(`/api/v1/products/${panels.productId ?? ''}/download`);
    expect(file.status()).toBe(200);
    expect(file.headers()['content-type']).toBe('image/gif');
    expect((await file.body()).subarray(0, 6).toString('latin1')).toBe('GIF89a');

    // A cross-fade of a line into itself: 30 scans, 1 held frame, 2 of change, 1 held, at 5 frames per second.
    const transition = await finished(request, server.url, {
      kind: 'transition',
      range: { from: '2026-11-14T12:00:00Z', to: '2026-11-14T12:10:00Z' },
      lines: [LINE, LINE],
      transition: { style: 'crossfade', holdMs: 200, transitionMs: 400 },
      fps: 5,
      maxSide: 512,
    });
    expect(transition.state).toBe('done');
    expect(transition.framesTotal).toBe(40);

    const listed = (await (await request.get('/api/v1/products?type=animation')).json()) as {
      items: { format: string }[];
    };
    expect(listed.items).toHaveLength(2);

    // MP4 is not simulated; a layout with too few panels is refused with the member at fault.
    const mp4 = await request.post('/api/v1/animations/compositions', {
      headers: { Origin: server.url },
      data: { kind: 'panels', range: RANGE, lines: [LINE, LINE], layout: 'side', format: 'mp4' },
    });
    expect(mp4.status()).toBe(422);
    const refused = await request.post('/api/v1/animations/compositions', {
      headers: { Origin: server.url },
      data: { kind: 'panels', range: RANGE, lines: [LINE], layout: 'side' },
    });
    expect(refused.status()).toBe(400);
    expect(((await refused.json()) as { error: { fields: { field: string }[] } }).error.fields[0]?.field).toBe('lines');
  });
});
