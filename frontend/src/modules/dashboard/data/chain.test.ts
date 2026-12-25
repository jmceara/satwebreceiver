// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { drawnStages, isChainMessage, rateOf, withSample, worstLoss, type ChainStageData, type InstanceChain, type Sample } from './chain';

const stage = (id: string, over: Partial<ChainStageData> = {}): ChainStageData => ({ stage: id, state: 'counting', unit: 'frames', in: 1000, out: 1000, lost: null, dropped: null, events: [], ...over });
const GOES: InstanceChain = {
  instance: 'goes-hrit',
  pipeline: 'goes-hrit',
  run: 1,
  running: true,
  stages: [
    stage('receiver', { unit: 'samples' }),
    stage('demodulator', { unit: 'samples' }),
    stage('frame-sync'),
    stage('error-correction', { out: 990, lost: [{ reason: 'uncorrectable', count: 10 }] }),
    stage('packets', { unit: 'packets', in: 500, out: 400, lost: [{ reason: 'sequence_gap', count: 100 }] }),
    stage('files', { unit: 'files', in: 40, out: 40 }),
    stage('images', { unit: 'images', in: 9, out: 9 }),
    stage('storage', { state: 'notImplemented', unit: 'products', in: null, out: null }),
  ],
};
const MEASURED: Readonly<Record<string, number>> = { 'pipeline.vcdus_skipped': 99, 'pipeline.images_discarded_incomplete': 1, 'pipeline.products_stored': 9, 'pipeline.storage_failures': 0, 'pipeline.products_skipped.text': 20, 'pipeline.products_skipped.dcs': 5 };
const live = (name: string) => MEASURED[name] ?? null;

describe('the signal chain of style C', () => {
  it('draws the seven stages, packets and files as one', () => {
    expect(drawnStages(GOES, live).map((entry) => entry.id)).toEqual(['receiver', 'demodulator', 'frame-sync', 'error-correction', 'packets', 'images', 'storage']);
  });

  it('tells damage from what a setting leaves out, each with its share of what entered', () => {
    const leaks = drawnStages(GOES, live).flatMap((entry) => entry.leaks);
    expect(leaks.map((leak) => [leak.id, leak.kind, leak.count, leak.share])).toEqual([
      ['uncorrectable', 'lost', 10, 0.01],
      ['sequence_gap', 'lost', 100, 0.2],
      ['skipped', 'dropped', 99, 0.1],
      ['incomplete', 'dropped', 1, 0.1],
      ['storageFailures', 'lost', 0, 0],
      ['notStored', 'dropped', 25, null],
    ]);
    expect(worstLoss(drawnStages(GOES, live))?.id).toBe('sequence_gap');
  });

  it('has no number for a stage without a counter, and none of the station when more than one reception shares them', () => {
    const storage = drawnStages(GOES, null).at(-1);
    expect(storage).toEqual({ id: 'storage', counted: false, out: null, leaks: [] });
    expect(drawnStages(GOES, () => null).flatMap((entry) => entry.leaks)).toHaveLength(2);
  });

  it('leaves out the stages a protocol does not have, and has no worst loss when nothing was lost', () => {
    const meteor = { ...GOES, stages: GOES.stages.filter((entry) => entry.stage !== 'frame-sync' && entry.stage !== 'files').map((entry) => ({ ...entry, lost: entry.lost === null ? null : [] })) };
    expect(drawnStages(meteor, null).map((entry) => entry.id)).not.toContain('frame-sync');
    expect(worstLoss(drawnStages(meteor, null))).toBeNull();
  });

  it('knows a rate only after ten seconds, and starts again with a new run', () => {
    const at = (time: number, out: number, run = 1): Sample => ({ time, run, out: { packets: out } });
    let samples: readonly Sample[] = withSample([], at(0, 0));
    samples = withSample(samples, at(5_000, 50));
    expect(rateOf(samples, 'packets')).toBeNull();
    samples = withSample(samples, at(20_000, 200));
    expect(rateOf(samples, 'packets')).toBe(10);
    expect(rateOf(samples, 'files')).toBeNull();
    expect(withSample(samples, at(100_000, 900))).toHaveLength(1);
    expect(withSample(samples, at(21_000, 1, 2))).toHaveLength(1);
  });

  it('accepts only a message with the shape of the channel', () => {
    expect(isChainMessage({ instances: [GOES] })).toBe(true);
    expect(isChainMessage({ instances: [{ ...GOES, stages: [{ stage: 'receiver' }] }] })).toBe(false);
    expect(isChainMessage(null)).toBe(false);
  });
});
