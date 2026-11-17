// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from '../../api/client';
import { isProductSeries } from '../../api/guards';
import type { LatestProduct } from '../../api/types';
import { type Cursor, DWELL_CHOICES, clampIndex, frameIntervalMs, holdMs, isIncompleteStatus, nextCursor } from './playback';
import {
  type AnimationParams,
  animationSearch,
  channelsOf,
  gapBoundaries,
  kindsOf,
  parseCustomTime,
  parseParams,
  regionsOf,
  resolveRange,
  resolveSelection,
  toApiTime,
  toSearchParams,
} from './series';

const NOW = new Date('2026-11-16T13:00:30.400Z');

function params(changes: Partial<AnimationParams> = {}): AnimationParams {
  return {
    satellite: 'sat-1',
    productType: 'image-abi',
    channel: '13',
    region: 'Full Disk',
    range: 'today-utc',
    from: null,
    to: null,
    fps: 6,
    mode: 'loop',
    ...changes,
  };
}

function product(channel: string | null, region: string | null, productType = 'image-abi'): LatestProduct {
  return {
    id: `${productType}-${channel ?? 'none'}-${region ?? 'none'}`,
    satellite: 'sat-1',
    productType,
    channel,
    region,
    time: '2026-11-16T12:00:00.000Z',
    status: 'complete',
    width: 10,
    height: 10,
  };
}

describe('the address of an animation', () => {
  it('round-trips every parameter', () => {
    const original = params({ range: 'custom', from: '2026-11-15T00:00:00Z', to: '2026-11-16T06:30:00Z', fps: 12, mode: 'rock' });
    const text = toSearchParams(original).toString();
    expect(text).toBe(
      'satellite=sat-1&productType=image-abi&channel=13&region=Full+Disk&range=custom&from=2026-11-15T00%3A00%3A00Z&to=2026-11-16T06%3A30%3A00Z&fps=12&mode=rock',
    );
    expect(parseParams(new URLSearchParams(text))).toEqual(original);
  });

  it('leaves out the default speed and mode, the times of a preset range and a channel or region the product has not', () => {
    expect(toSearchParams(params({ channel: null, region: null, from: '2026-11-15T00:00:00Z' })).toString()).toBe(
      'satellite=sat-1&productType=image-abi&range=today-utc',
    );
    expect(parseParams(new URLSearchParams('satellite=sat-1&productType=image-abi'))).toEqual(
      params({ channel: null, region: null }),
    );
  });

  it('takes the default for what is missing or wrong', () => {
    const parsed = parseParams(new URLSearchParams('range=yesterday&fps=0&mode=zigzag&channel='));
    expect(parsed).toEqual({
      satellite: null,
      productType: null,
      channel: null,
      region: null,
      range: 'today-utc',
      from: null,
      to: null,
      fps: 6,
      mode: 'loop',
    });
    for (const fps of ['21', '2.5', 'fast', '-3']) {
      expect(parseParams(new URLSearchParams(`fps=${fps}`)).fps).toBe(6);
    }
    expect(parseParams(new URLSearchParams('fps=20')).fps).toBe(20);
    expect(parseParams(new URLSearchParams('fps=1')).fps).toBe(1);
  });

  it('builds the address the Animate actions open: the product over today (UTC)', () => {
    expect(animationSearch({ satellite: 'sat-1', productType: 'image-abi', channel: '13', region: 'Full Disk' })).toBe(
      '?satellite=sat-1&productType=image-abi&channel=13&region=Full+Disk&range=today-utc',
    );
    expect(animationSearch({ satellite: 'sat-1', productType: 'image-other', channel: null, region: null })).toBe(
      '?satellite=sat-1&productType=image-other&range=today-utc',
    );
  });

  it('reads only valid UTC times of the address', () => {
    expect(parseCustomTime('2026-11-15T10:30:00Z')?.toISOString()).toBe('2026-11-15T10:30:00.000Z');
    expect(parseCustomTime('2026-11-15T10:30Z')?.toISOString()).toBe('2026-11-15T10:30:00.000Z');
    for (const bad of ['2026-02-30T00:00:00Z', '2026-11-15T25:00:00Z', '2026-11-15 10:30:00Z', '2026-11-15T10:30:00+01:00', 'x', '']) {
      expect(parseCustomTime(bad), bad).toBeNull();
    }
    expect(parseCustomTime(null)).toBeNull();
    expect(toApiTime(new Date('2026-11-15T10:30:00.987Z'))).toBe('2026-11-15T10:30:00Z');
  });
});

describe('the ranges', () => {
  const resolve = (range: AnimationParams['range'], from: string | null = null, to: string | null = null) =>
    resolveRange({ range, from, to }, NOW);

  it('runs today in UTC from 00:00 to the next whole second after now', () => {
    const result = resolve('today-utc');
    expect(result.ok && [result.from.toISOString(), result.to.toISOString()]).toEqual([
      '2026-11-16T00:00:00.000Z',
      '2026-11-16T13:00:31.000Z',
    ]);
  });

  it('runs today in the local time from local midnight', () => {
    const result = resolve('today-local');
    const midnight = new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate());
    expect(result.ok && result.from.getTime()).toBe(midnight.getTime());
    expect(result.ok && result.to.toISOString()).toBe('2026-11-16T13:00:31.000Z');
  });

  it.each([
    ['3h', '2026-11-16T10:00:31.000Z'],
    ['6h', '2026-11-16T07:00:31.000Z'],
    ['12h', '2026-11-16T01:00:31.000Z'],
    ['24h', '2026-11-15T13:00:31.000Z'],
  ] as const)('runs the last %s up to now', (range, from) => {
    const result = resolve(range);
    expect(result.ok && [result.from.toISOString(), result.to.toISOString()]).toEqual([from, '2026-11-16T13:00:31.000Z']);
  });

  it('takes a custom interval as the address gives it and says what is wrong with one that is not valid', () => {
    const good = resolve('custom', '2026-11-14T00:00:00Z', '2026-11-15T00:00:00Z');
    expect(good.ok && good.to.toISOString()).toBe('2026-11-15T00:00:00.000Z');
    expect(resolve('custom', '2026-11-14T00:00:00Z', null)).toEqual({ ok: false, reason: 'incomplete' });
    expect(resolve('custom', 'x', '2026-11-15T00:00:00Z')).toEqual({ ok: false, reason: 'incomplete' });
    expect(resolve('custom', '2026-11-15T00:00:00Z', '2026-11-15T00:00:00Z')).toEqual({ ok: false, reason: 'order' });
    expect(resolve('custom', '2026-11-15T00:00:00Z', '2026-11-14T00:00:00Z')).toEqual({ ok: false, reason: 'order' });
    expect(resolve('custom', '2026-11-01T00:00:00Z', '2026-11-08T00:00:01Z')).toEqual({ ok: false, reason: 'tooLong' });
    expect(resolve('custom', '2026-11-01T00:00:00Z', '2026-11-08T00:00:00Z').ok).toBe(true);
  });
});

describe('the product of an animation', () => {
  const items = [
    product('2', 'Full Disk'),
    product('13', 'Full Disk'),
    product('13', 'Mesoscale 1'),
    product(null, null, 'image-other'),
  ];

  it('lists the kinds, and the channels and regions of one kind', () => {
    expect(kindsOf(items)).toEqual(['image-abi', 'image-other']);
    expect(channelsOf(items, 'image-abi')).toEqual(['2', '13']);
    expect(channelsOf(items, 'image-other')).toEqual([null]);
    expect(regionsOf(items, 'image-abi', '13')).toEqual(['Full Disk', 'Mesoscale 1']);
    expect(regionsOf(items, 'image-other', null)).toEqual([null]);
  });

  it('keeps what the station has and falls back to the nearest product that it has', () => {
    const resolve = (productType: string | null, channel: string | null, region: string | null) =>
      resolveSelection(items, { productType, channel, region });
    expect(resolve('image-abi', '13', 'Mesoscale 1')).toEqual({ productType: 'image-abi', channel: '13', region: 'Mesoscale 1' });
    expect(resolve('image-other', null, null)).toEqual({ productType: 'image-other', channel: null, region: null });
    // The channel is kept when the region is not there; the kind when the channel is not.
    expect(resolve('image-abi', '13', 'Nowhere')).toEqual({ productType: 'image-abi', channel: '13', region: 'Full Disk' });
    expect(resolve('image-abi', '99', null)).toEqual({ productType: 'image-abi', channel: '2', region: 'Full Disk' });
    expect(resolve(null, null, null)).toEqual({ productType: 'image-abi', channel: '2', region: 'Full Disk' });
    expect(resolveSelection([], { productType: 'image-abi', channel: null, region: null })).toBeNull();
  });

  it('puts a gap before the frame that follows it, or after the last frame', () => {
    const frames = [{ time: '2026-11-16T00:00:00.000Z' }, { time: '2026-11-16T00:30:00.000Z' }, { time: '2026-11-16T02:00:00.000Z' }];
    const gap = (from: string, to: string) => ({ from, to });
    expect(
      gapBoundaries(frames, [
        gap('2026-11-15T23:00:00.000Z', '2026-11-16T00:00:00.000Z'),
        gap('2026-11-16T00:30:00.000Z', '2026-11-16T02:00:00.000Z'),
        gap('2026-11-16T02:00:00.000Z', '2026-11-16T05:00:00.000Z'),
      ]),
    ).toEqual([0, 2, 3]);
  });
});

describe('the body of the series resource', () => {
  const frame = { id: 'a'.repeat(32), time: '2026-11-16T00:00:00.000Z', status: 'complete' };
  it('accepts the documented shape and refuses a wrong one', () => {
    const body = { frames: [frame], gaps: [{ from: 'a', to: 'b', missingFrames: 2 }], truncated: false };
    expect(isProductSeries(body)).toBe(true);
    expect(isProductSeries({ ...body, frames: [] })).toBe(true);
    expect(isProductSeries({ ...body, truncated: 'no' })).toBe(false);
    expect(isProductSeries({ ...body, frames: [{ ...frame, status: 'bad' }] })).toBe(false);
    expect(isProductSeries({ ...body, gaps: [{ from: 'a', to: 'b', missingFrames: -1 }] })).toBe(false);
    expect(isProductSeries({ frames: [], gaps: [] })).toBe(false);
  });
});

describe('the rules of the playback', () => {
  const always: (index: number) => boolean = () => true;
  const walk = (start: Cursor, count: number, steps: number, mode: 'loop' | 'rock', usable = always) => {
    const seen: number[] = [];
    let cursor = start;
    for (let n = 0; n < steps; n += 1) {
      cursor = nextCursor(cursor, count, usable, mode);
      seen.push(cursor.index);
    }
    return seen;
  };

  it('goes back to the first frame after the last in loop mode', () => {
    expect(walk({ index: 0, direction: 1 }, 4, 6, 'loop')).toEqual([1, 2, 3, 0, 1, 2]);
  });

  it('reverses at both ends in back-and-forth mode and shows each end once per pass', () => {
    expect(walk({ index: 0, direction: 1 }, 4, 8, 'rock')).toEqual([1, 2, 3, 2, 1, 0, 1, 2]);
    expect(walk({ index: 1, direction: -1 }, 3, 4, 'rock')).toEqual([0, 1, 2, 1]);
  });

  it('passes over the frames that may not be shown, and stays when none may', () => {
    const odd = (index: number) => index % 2 === 1;
    expect(walk({ index: 0, direction: 1 }, 6, 4, 'loop', odd)).toEqual([1, 3, 5, 1]);
    expect(walk({ index: 1, direction: 1 }, 6, 5, 'rock', odd)).toEqual([3, 5, 3, 1, 3]);
    const none = nextCursor({ index: 2, direction: 1 }, 5, () => false, 'loop');
    expect(none).toEqual({ index: 2, direction: 1 });
    expect(nextCursor({ index: 0, direction: 1 }, 1, always, 'loop')).toEqual({ index: 0, direction: 1 });
  });

  it('holds a frame for its interval and the last frame for the dwell as well', () => {
    expect(frameIntervalMs(5)).toBe(200);
    expect(frameIntervalMs(20)).toBe(50);
    expect(holdMs({ index: 2, direction: 1 }, 5, 200, 1000)).toBe(200);
    expect(holdMs({ index: 4, direction: 1 }, 5, 200, 1000)).toBe(1200);
    expect(holdMs({ index: 4, direction: 1 }, 5, 200, 0)).toBe(200);
    expect(DWELL_CHOICES).toEqual([0, 500, 1000, 2000]);
  });

  it('knows which frames are incomplete and keeps a frame number inside the series', () => {
    expect(['incomplete', 'in_progress'].every((status) => isIncompleteStatus(status as 'incomplete'))).toBe(true);
    expect(isIncompleteStatus('complete')).toBe(false);
    expect(isIncompleteStatus('unknown')).toBe(false);
    expect([clampIndex(-1, 5), clampIndex(2, 5), clampIndex(9, 5), clampIndex(3, 0)]).toEqual([0, 2, 4, 0]);
  });
});

describe('the request of the series', () => {
  it('names the product and the range, with an empty value for a channel or region the product has not', async () => {
    const fetchMock = vi.fn<typeof fetch>(() =>
      Promise.resolve(
        new Response(JSON.stringify({ frames: [], gaps: [], truncated: false }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        }),
      ),
    );
    const client = createApiClient({ fetch: fetchMock });
    const query = {
      satellite: 'sat-1',
      productType: 'image-abi',
      channel: null,
      region: 'Full Disk',
      from: '2026-11-16T00:00:00Z',
      to: '2026-11-16T13:00:31Z',
    };
    await expect(client.getProductSeries(query)).resolves.toEqual({ frames: [], gaps: [], truncated: false });
    const [url] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe(
      '/api/v1/products/series?satellite=sat-1&productType=image-abi&channel=&region=Full+Disk&from=2026-11-16T00%3A00%3A00Z&to=2026-11-16T13%3A00%3A31Z',
    );
  });
});
