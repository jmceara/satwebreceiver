// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { LatestProduct, SeriesFrame } from '../../api/types';
import {
  apiLine,
  buildContactSheetRequest,
  buildPanelsRequest,
  buildTransitionRequest,
  closestFrame,
  layoutColumns,
  type LineRef,
  lineKey,
  lineOfProduct,
  linesOf,
  matchLine,
  matchRange,
  seriesQueryOf,
  sheetColumns,
  transitionFrameTotal,
  utf8Length,
} from './compositionRequest';

// Synthetic frames and lines of the shape of the series and latest endpoints; no real station data.
function frame(id: number, time: string): SeriesFrame {
  return { id: id.toString(16).padStart(32, '0'), time, status: 'complete' };
}

const IR: LineRef = { kind: 'image-abi', channel: '13', region: 'Full Disk' };
const VIS: LineRef = { kind: 'image-abi', channel: '2', region: 'Full Disk' };
const RULE: LineRef = { kind: 'enhanced#fc', channel: null, region: null };

describe('the product lines', () => {
  it('are told apart by kind, channel and region, and by the rule of an enhanced product', () => {
    expect(lineKey(IR)).not.toBe(lineKey(VIS));
    expect(lineKey(IR)).toBe(lineKey({ ...IR }));
    expect(lineKey({ kind: 'image-abi', channel: null, region: null })).not.toBe(lineKey({ kind: 'image-abi', channel: '', region: 'x' }));
  });

  it('are the distinct lines of the latest images, in the order they appear', () => {
    const latest = (n: number, changes: Partial<LatestProduct>): LatestProduct => ({
      id: String(n).padStart(32, '0'),
      satellite: 'sat-1',
      productType: 'image-abi',
      channel: '13',
      region: 'Full Disk',
      time: '2026-11-16T12:00:00Z',
      status: 'complete',
      width: 400,
      height: 200,
      ...changes,
    });
    const items = [latest(1, {}), latest(2, { channel: '2' }), latest(3, {}), latest(4, { productType: 'enhanced', rule: 'fc', channel: null, region: null })];
    expect(linesOf(items)).toEqual([IR, VIS, RULE]);
    // The animations and the contact sheets the station made are not lines to compare.
    expect(linesOf([...items, latest(5, { productType: 'animation' }), latest(6, { productType: 'contact-sheet' })])).toEqual([IR, VIS, RULE]);
    expect(lineOfProduct(items[3] as LatestProduct)).toEqual(RULE);
  });

  it('are named in a request without the channel, region, rule or label the product has not', () => {
    expect(apiLine('sat-1', IR, '')).toEqual({ satellite: 'sat-1', productType: 'image-abi', channel: '13', region: 'Full Disk' });
    expect(apiLine('sat-1', RULE, '  Fire colours ')).toEqual({ satellite: 'sat-1', productType: 'enhanced', rule: 'fc', label: 'Fire colours' });
    expect(apiLine('sat-1', { kind: 'image-abi', channel: '', region: null }, '')).toEqual({ satellite: 'sat-1', productType: 'image-abi' });
  });

  it('become the series query of a line over a range', () => {
    const from = new Date('2026-11-16T00:00:00Z');
    const to = new Date('2026-11-17T00:00:00Z');
    expect(seriesQueryOf('sat-1', IR, from, to)).toEqual({
      satellite: 'sat-1',
      productType: 'image-abi',
      channel: '13',
      region: 'Full Disk',
      from: '2026-11-16T00:00:00Z',
      to: '2026-11-17T00:00:00Z',
    });
    expect(seriesQueryOf('sat-1', RULE, from, to)).toMatchObject({ productType: 'enhanced', rule: 'fc', channel: null, region: null });
  });
});

describe('the matching of the frames of a line to the scans of the first one', () => {
  const other = [frame(1, '2026-11-16T00:00:30Z'), frame(2, '2026-11-16T00:20:00Z'), frame(3, '2026-11-16T00:49:00Z'), frame(4, '2026-11-16T01:00:59Z')];

  it('takes the closest frame within the tolerance, and no frame further away', () => {
    expect(closestFrame(other, Date.parse('2026-11-16T00:00:00Z'), 60)?.id).toBe(other[0]?.id);
    // 61 seconds from the nearest frame: a gap, never the frame of another time.
    expect(closestFrame(other, Date.parse('2026-11-16T00:10:00Z'), 60)).toBeNull();
    expect(closestFrame(other, Date.parse('2026-11-16T00:21:00Z'), 60)?.id).toBe(other[1]?.id);
    expect(closestFrame(other, Date.parse('2026-11-16T00:21:01Z'), 60)).toBeNull();
    expect(closestFrame([], 0, 60)).toBeNull();
  });

  it('takes the earlier of two frames that are equally close, and ignores a time that is not one', () => {
    const pair = [frame(1, '2026-11-16T00:00:00Z'), frame(2, '2026-11-16T00:00:20Z'), { ...frame(3, 'nope'), id: 'x'.repeat(32) }];
    expect(closestFrame(pair, Date.parse('2026-11-16T00:00:10Z'), 60)?.id).toBe(pair[0]?.id);
  });

  it('counts the scans that have a frame and the gaps, in the order of the scans', () => {
    const first = [
      frame(10, '2026-11-16T00:00:00Z'),
      frame(11, '2026-11-16T00:10:00Z'),
      frame(12, '2026-11-16T00:20:00Z'),
      frame(13, '2026-11-16T00:50:00Z'),
      frame(14, '2026-11-16T01:00:00Z'),
    ];
    const match = matchLine(first, other, 60);
    expect(match.total).toBe(5);
    expect(match.matched).toBe(4);
    expect(match.gaps).toBe(1);
    expect(match.frames.map((entry) => entry?.id ?? null)).toEqual([other[0]?.id, null, other[1]?.id, other[2]?.id, other[3]?.id]);
    expect(matchLine(first, [], 60)).toMatchObject({ matched: 0, gaps: 5 });
    expect(matchLine([], other, 60)).toMatchObject({ total: 0, matched: 0, gaps: 0 });
  });

  it('reads the other lines over the range widened by the tolerance, within the longest range', () => {
    const range = matchRange(new Date('2026-11-16T00:00:00Z'), new Date('2026-11-17T00:00:00Z'), 60);
    expect(range.from.toISOString()).toBe('2026-11-15T23:59:00.000Z');
    expect(range.to.toISOString()).toBe('2026-11-17T00:01:00.000Z');
    const week = matchRange(new Date('2026-11-09T00:00:00Z'), new Date('2026-11-16T00:00:00Z'), 60);
    expect(week.to.getTime() - week.from.getTime()).toBe(7 * 24 * 3_600_000);
  });
});

describe('the sizes the server works out', () => {
  it('counts the frames of a transition as the server does: hold, change, hold, for every scan', () => {
    // 800 ms at 8 frames/s is 6 frames, and 1000 ms is 8: 2 * 6 + 8 = 20 for each scan.
    expect(transitionFrameTotal(10, 800, 1000, 8)).toBe(200);
    // A hold and a change are at least one frame, even when they are shorter than one.
    expect(transitionFrameTotal(3, 0, 100, 1)).toBe(3 * (2 + 1));
    expect(transitionFrameTotal(0, 800, 1000, 8)).toBe(0);
    expect(transitionFrameTotal(100, 5000, 5000, 20)).toBe(100 * (2 * 100 + 100));
  });

  it('puts the panels and the sheet in as square a grid as it can, wider than tall', () => {
    expect([1, 2, 3, 4, 5, 6, 7, 9].map(sheetColumns)).toEqual([1, 2, 2, 2, 3, 3, 3, 3]);
    expect(layoutColumns('side')).toBe(2);
    expect(layoutColumns('grid2x2')).toBe(2);
    expect(layoutColumns('grid3x3')).toBe(3);
  });

  it('counts the bytes of a label, not its characters', () => {
    expect(utf8Length('abc')).toBe(3);
    expect(utf8Length('café')).toBe(5);
    expect(utf8Length('é'.repeat(32))).toBe(64);
    expect(utf8Length('é'.repeat(33))).toBe(66);
  });
});

describe('the request bodies', () => {
  const range = { from: '2026-11-16T00:00:00Z', to: '2026-11-16T13:00:31Z' };

  it('of the panels name the first line first, with the layout and the settings', () => {
    expect(
      buildPanelsRequest('sat-1', range, [{ line: IR, label: 'IR' }, { line: VIS, label: '' }, { line: RULE, label: ' Fire ' }], {
        layout: 'grid2x2',
        fps: 6,
        maxSide: 768,
        format: 'gif',
        dwellLastMs: 1000,
      }),
    ).toEqual({
      kind: 'panels',
      range,
      lines: [
        { satellite: 'sat-1', productType: 'image-abi', channel: '13', region: 'Full Disk', label: 'IR' },
        { satellite: 'sat-1', productType: 'image-abi', channel: '2', region: 'Full Disk' },
        { satellite: 'sat-1', productType: 'enhanced', rule: 'fc', label: 'Fire' },
      ],
      layout: 'grid2x2',
      fps: 6,
      maxSide: 768,
      format: 'gif',
      dwellLastMs: 1000,
    });
  });

  it('of a transition name exactly two lines, the style and the times', () => {
    expect(
      buildTransitionRequest('sat-1', range, [{ line: IR, label: '' }, { line: VIS, label: 'Visible' }], {
        style: 'wipe',
        holdMs: 500,
        transitionMs: 1500,
        fps: 8,
        maxSide: 512,
        format: 'mp4',
      }),
    ).toEqual({
      kind: 'transition',
      range,
      lines: [
        { satellite: 'sat-1', productType: 'image-abi', channel: '13', region: 'Full Disk' },
        { satellite: 'sat-1', productType: 'image-abi', channel: '2', region: 'Full Disk', label: 'Visible' },
      ],
      transition: { style: 'wipe', holdMs: 500, transitionMs: 1500 },
      fps: 8,
      maxSide: 512,
      format: 'mp4',
    });
  });

  it('of a contact sheet list the products in order, and the labels only when there is one', () => {
    const a = 'a'.repeat(32);
    const b = 'b'.repeat(32);
    expect(buildContactSheetRequest([{ id: a, label: '' }, { id: b, label: '' }], { maxSide: 768, format: 'png' })).toEqual({
      kind: 'contactSheet',
      productIds: [a, b],
      maxSide: 768,
      format: 'png',
    });
    expect(buildContactSheetRequest([{ id: a, label: ' IR ' }, { id: b, label: '' }], { maxSide: 512, format: 'jpeg' })).toEqual({
      kind: 'contactSheet',
      productIds: [a, b],
      labels: ['IR', null],
      maxSide: 512,
      format: 'jpeg',
    });
  });
});
