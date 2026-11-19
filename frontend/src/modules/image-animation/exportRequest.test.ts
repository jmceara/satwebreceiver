// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { AnimationExportJob, SeriesFrame } from '../../api/types';
import { buildExportRequest, clampTo, exportSeriesOf, parseSeconds, parseWhole } from './exportRequest';
import { isActive, mergeJob } from './useAnimationExport';

const SETTINGS = { format: 'gif', maxSide: 720, fps: 6, dwellLastMs: 1000 } as const;

function frame(id: string, time: string): SeriesFrame {
  return { id, time, status: 'complete' };
}

function job(changes: Partial<AnimationExportJob> = {}): AnimationExportJob {
  return {
    id: 'job-1',
    state: 'running',
    format: 'gif',
    framesDone: 2,
    framesTotal: 5,
    framesSkipped: 0,
    productId: null,
    error: null,
    queuedAt: '2026-11-16T13:00:00Z',
    ...changes,
  };
}

describe('the series of an export', () => {
  const from = new Date('2026-11-16T00:00:00Z');
  const to = new Date('2026-11-16T13:00:31Z');

  it('names the product, the channel and the region, and leaves out what the product has not', () => {
    expect(exportSeriesOf({ satellite: 's', productType: 'image-abi', channel: '13', region: 'Full Disk' }, from, to)).toEqual({
      satellite: 's',
      productType: 'image-abi',
      channel: '13',
      region: 'Full Disk',
      from: '2026-11-16T00:00:00Z',
      to: '2026-11-16T13:00:31Z',
    });
    const bare = exportSeriesOf({ satellite: 's', productType: 'image-other', channel: null, region: '' }, from, to);
    expect(bare).not.toHaveProperty('channel');
    expect(bare).not.toHaveProperty('region');
    expect(bare).not.toHaveProperty('rule');
  });

  it('splits the rule of automatic enhanced products from the product type', () => {
    const series = exportSeriesOf({ satellite: 's', productType: 'image-abi#ir-colour', channel: '13', region: null }, from, to);
    expect(series.productType).toBe('image-abi');
    expect(series.rule).toBe('ir-colour');
  });
});

describe('the request of an export', () => {
  const series = exportSeriesOf(
    { satellite: 's', productType: 'image-abi', channel: '13', region: null },
    new Date('2026-11-16T00:00:00Z'),
    new Date('2026-11-16T13:00:31Z'),
  );

  it('sends the frames in the order given and every setting', () => {
    const request = buildExportRequest(series, [frame('a', '2026-11-16T00:10:00.000Z'), frame('b', '2026-11-16T00:20:00.000Z')], SETTINGS);
    expect(request).toEqual({
      series,
      frameIds: ['a', 'b'],
      fps: 6,
      maxSide: 720,
      format: 'gif',
      dwellLastMs: 1000,
    });
  });

  it('widens the window to hold a frame that a moving range left outside it', () => {
    const request = buildExportRequest(
      series,
      [frame('early', '2026-11-15T23:59:30.250Z'), frame('late', '2026-11-16T13:00:31.900Z')],
      SETTINGS,
    );
    expect(request.series.from).toBe('2026-11-15T23:59:30Z');
    expect(request.series.to).toBe('2026-11-16T13:00:32Z');
  });
});

describe('the fields of the settings', () => {
  const range = { min: 1, max: 30 };

  it('clamp a value into the limits', () => {
    expect(clampTo(50, range)).toBe(30);
    expect(clampTo(0, range)).toBe(1);
    expect(clampTo(8, range)).toBe(8);
  });

  it('read a whole number inside the limits and nothing else', () => {
    expect(parseWhole('6', range)).toBe(6);
    expect(parseWhole(' 30 ', range)).toBe(30);
    for (const text of ['', '0', '31', '1.5', '-2', 'abc', '1e1']) expect(parseWhole(text, range)).toBeNull();
  });

  it('read seconds, with a point or a comma, as whole milliseconds inside the limits', () => {
    const dwell = { min: 0, max: 10_000 };
    expect(parseSeconds('1.5', dwell)).toBe(1500);
    expect(parseSeconds('0,25', dwell)).toBe(250);
    expect(parseSeconds('0', dwell)).toBe(0);
    expect(parseSeconds('10', dwell)).toBe(10_000);
    for (const text of ['', '10.01', '-1', 'x', '1.']) expect(parseSeconds(text, dwell)).toBeNull();
  });
});

describe('following a job', () => {
  it('tells an active job from an ended one', () => {
    expect(isActive(null)).toBe(false);
    expect(isActive(job({ state: 'queued' }))).toBe(true);
    expect(isActive(job({ state: 'running' }))).toBe(true);
    for (const state of ['done', 'failed', 'cancelled'] as const) expect(isActive(job({ state }))).toBe(false);
  });

  it('takes progress, never goes back, and ignores another job', () => {
    const held = job({ framesDone: 3 });
    expect(mergeJob(held, job({ framesDone: 4 })).framesDone).toBe(4);
    expect(mergeJob(held, job({ framesDone: 1 })).framesDone).toBe(3);
    expect(mergeJob(held, job({ state: 'queued', framesDone: 0 })).state).toBe('running');
    expect(mergeJob(held, job({ id: 'job-2', state: 'done' }))).toBe(held);
  });

  it('keeps an ended job final', () => {
    const done = job({ state: 'done', framesDone: 5, productId: 'p' });
    expect(mergeJob(done, job({ state: 'running', framesDone: 1 }))).toBe(done);
    const queued = job({ state: 'queued', framesDone: 0 });
    expect(mergeJob(queued, done)).toBe(done);
  });
});
