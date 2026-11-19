// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { SdrAppliedGain, SdrCapabilities, SdrDevice, SdrDeviceStatus, SdrGainModel, SdrLiveSetting } from '../../api/types';
import { CONTINUOUS_STEP_DB, liveGainOf, nextValue, positionOf, requestFor, requestOfApplied, sameGain, type GainControl } from './liveGain';

function device(lifecycle: string | null = 'streaming', owner: { pipeline: string; liveSettings?: SdrLiveSetting[] } | null = null): SdrDevice {
  return {
    id: 'simulated:sn:a',
    driver: 'simulated',
    manufacturer: 'm',
    model: 'x',
    serial: null,
    firmware: null,
    simulated: true,
    stableIdentifier: true,
    detected: true,
    configured: true,
    availability: { state: 'owned', lifecycle, standardState: 'Running', reason: null, owner },
    capabilities: 'live',
  };
}

function capabilities(gain: SdrGainModel, gainWhileStreaming = true): SdrCapabilities {
  return {
    revision: 1,
    frequencies: { kind: 'ranges', ranges: [{ min: 1, max: 2, step: null }] },
    sampleRates: { kind: 'list', values: [1] },
    bandwidths: null,
    gain,
    agcModes: ['auto'],
    biasTee: { supported: false, readback: null, voltageMv: null, maxCurrentMa: null, limitations: [] },
    temperatureSensor: false,
    formats: [{ format: 'cu8', resolutionBits: 8 }],
    streamingChanges: { frequency: true, sampleRate: false, bandwidth: false, gain: gainWhileStreaming, agc: true, biasTee: true },
    deviceSettings: [],
  };
}

function status(gain: SdrAppliedGain | undefined, agc: string | null = null, lifecycle = 'streaming'): SdrDeviceStatus {
  return {
    device: 'simulated:sn:a',
    state: { lifecycle, standardState: 'Running', reason: null },
    settings: { frequencyHz: 1, sampleRateSps: 1, bandwidthHz: null, ...(gain === undefined ? {} : { gain }), agc: { mode: agc } },
  };
}

/** Continuous gain model: overall 0 to 45 dB in 0.5 dB steps (simulated A of the mockup). */
const STEPPED: SdrGainModel = { stages: [], overall: { kind: 'ranges', ranges: [{ min: 0, max: 45, step: 0.5 }] }, presets: [] };
/** Discrete values: 0, 10, 20, 30, 40 dB (simulated B of the mockup). */
const LIST: SdrGainModel = { stages: [], overall: { kind: 'list', values: [0, 10, 20, 30, 40] }, presets: [] };
/** A continuous range without a declared step. */
const CONTINUOUS: SdrGainModel = { stages: [], overall: { kind: 'ranges', ranges: [{ min: -1, max: 49.6, step: null }] }, presets: [] };
/** Named stages, one in dB with discrete values and one as an index; and a preset. */
const STAGED: SdrGainModel = {
  stages: [
    { name: 'lna', scale: { kind: 'decibels', values: { kind: 'list', values: [0, 3.7, 7.7, 12.5, 15.7] } } },
    { name: 'vga', scale: { kind: 'index', max: 15 } },
  ],
  overall: null,
  presets: [{ name: 'linearity', maxIndex: 21 }],
};

function controlOf(model: SdrGainModel, gain: SdrAppliedGain, stage: string | null = null): GainControl {
  const live = liveGainOf(device(), status(gain), capabilities(model), stage);
  expect(live.lock).toBeNull();
  if (live.control === null) throw new Error('no control');
  return live.control;
}

describe('the gain control follows the declared gain model', () => {
  it('moves a stepped overall gain by its own step and stops at its limits', () => {
    const mid = controlOf(STEPPED, { overallDb: 30 });
    expect(mid).toMatchObject({ kind: 'overall', unit: 'dB', min: 0, max: 45, step: 0.5, continuous: false });
    expect(nextValue(mid, 1)).toBe(30.5);
    expect(nextValue(mid, -1)).toBe(29.5);
    // A value between two steps (as a device may report) goes to the next point of the grid.
    expect(nextValue(controlOf(STEPPED, { overallDb: 30.2 }), 1)).toBe(30.5);
    expect(nextValue(controlOf(STEPPED, { overallDb: 30.2 }), -1)).toBe(30);
    expect(nextValue(controlOf(STEPPED, { overallDb: 45 }), 1)).toBeNull();
    expect(nextValue(controlOf(STEPPED, { overallDb: 0 }), -1)).toBeNull();
    expect(nextValue(controlOf(STEPPED, { overallDb: 44.8 }), 1)).toBe(45);
  });

  it('moves a list of values to the neighbouring value', () => {
    const at20 = controlOf(LIST, { overallDb: 20 });
    expect(at20).toMatchObject({ min: 0, max: 40, step: null });
    expect(nextValue(at20, 1)).toBe(30);
    expect(nextValue(at20, -1)).toBe(10);
    expect(nextValue(controlOf(LIST, { overallDb: 40 }), 1)).toBeNull();
    expect(nextValue(controlOf(LIST, { overallDb: 0 }), -1)).toBeNull();
  });

  it('moves a continuous range by the stated step, clamped to its ends', () => {
    const control = controlOf(CONTINUOUS, { overallDb: 49 });
    expect(control.continuous).toBe(true);
    expect(control.step).toBeNull();
    expect(nextValue(control, 1)).toBe(49.6);
    expect(nextValue(control, -1)).toBe(49 - CONTINUOUS_STEP_DB);
    expect(nextValue(controlOf(CONTINUOUS, { overallDb: 49.6 }), 1)).toBeNull();
  });

  it('moves a stage in dB through its values and an index stage by one, each with its own limits', () => {
    const applied: SdrAppliedGain = { stages: [{ stage: 'lna', db: 7.7, index: null }, { stage: 'vga', db: null, index: 15 }] };
    const lna = controlOf(STAGED, applied);
    expect(lna).toMatchObject({ kind: 'stage', name: 'lna', unit: 'dB', min: 0, max: 15.7 });
    expect(nextValue(lna, 1)).toBe(12.5);
    expect(requestFor(lna, 12.5)).toEqual({ stages: [{ stage: 'lna', db: 12.5 }] });
    const vga = controlOf(STAGED, applied, 'vga');
    expect(vga).toMatchObject({ kind: 'stage', name: 'vga', unit: 'index', min: 0, max: 15, current: 15 });
    expect(nextValue(vga, 1)).toBeNull();
    expect(nextValue(vga, -1)).toBe(14);
    expect(requestFor(vga, 14)).toEqual({ stages: [{ stage: 'vga', index: 14 }] });
    expect(liveGainOf(device(), status(applied), capabilities(STAGED)).stages).toEqual(['lna', 'vga']);
  });

  it('moves a preset index between 0 and its declared maximum', () => {
    const preset = controlOf(STAGED, { preset: 'linearity', index: 21 });
    expect(preset).toMatchObject({ kind: 'preset', name: 'linearity', unit: 'index', min: 0, max: 21 });
    expect(nextValue(preset, 1)).toBeNull();
    expect(nextValue(controlOf(STAGED, { preset: 'linearity', index: 0 }), -1)).toBeNull();
    expect(requestFor(preset, 20)).toEqual({ preset: 'linearity', index: 20 });
    expect(positionOf(preset)).toBe(1);
  });
});

describe('the buttons are locked with a reason', () => {
  const caps = capabilities(STEPPED);
  const applied = { overallDb: 20 };
  it('when there is nothing to control', () => {
    expect(liveGainOf(null, null, caps).lock).toBe('noDevice');
    expect(liveGainOf(device('free'), null, caps).lock).toBe('notOpen');
    expect(liveGainOf(device(), status(applied), null).lock).toBe('capabilitiesUnknown');
    expect(liveGainOf(device(), status(applied), capabilities({ stages: [], overall: null, presets: [] })).lock).toBe('noGain');
    expect(liveGainOf(device(), status(undefined), caps).lock).toBe('notConfigured');
    expect(liveGainOf(device(), { ...status(applied), settings: null }, caps).lock).toBe('notConfigured');
    // An applied preset the capabilities do not declare: nothing is assumed.
    expect(liveGainOf(device(), status({ preset: 'other', index: 1 }), caps).lock).toBe('noGain');
  });

  it('when the driver does not accept a gain change while streaming, but not while only connected', () => {
    const fixed = capabilities(LIST, false);
    const streaming = liveGainOf(device('streaming'), status(applied), fixed);
    expect(streaming.lock).toBe('streaming');
    expect(streaming.control?.current).toBe(20);
    expect(liveGainOf(device('connected'), status(applied, null, 'connected'), fixed).lock).toBeNull();
  });

  it('when the AGC is on, and when a pipeline reads the device', () => {
    expect(liveGainOf(device(), status(applied, 'auto'), caps).lock).toBe('agc');
    const owned = liveGainOf(device('streaming', { pipeline: 'goes-19' }), status(applied), caps);
    expect(owned.lock).toBe('pipeline');
    expect(owned.pipeline).toBe('goes-19');
  });

  it('not while a pipeline receives when the station lets the gain change (ADR-029), still with the AGC and the driver', () => {
    const live = device('streaming', { pipeline: 'goes-19', liveSettings: ['gain', 'agc', 'biasTee'] });
    const free = liveGainOf(live, status(applied), caps);
    expect(free.lock).toBeNull();
    expect(free.pipeline).toBe('goes-19');
    expect(liveGainOf(live, status(applied, 'auto'), caps).lock).toBe('agc');
    expect(liveGainOf(live, status(applied), capabilities(LIST, false)).lock).toBe('streaming');
    expect(liveGainOf(device('streaming', { pipeline: 'goes-19', liveSettings: ['agc'] }), status(applied), caps).lock).toBe('pipeline');
  });
});

describe('restore helpers', () => {
  it('turn an applied gain back into a request and compare gains within 1 mdB', () => {
    expect(requestOfApplied({ overallDb: 20 })).toEqual({ overallDb: 20 });
    expect(requestOfApplied({ preset: 'p', index: 3 })).toEqual({ preset: 'p', index: 3 });
    expect(requestOfApplied({ stages: [{ stage: 'lna', db: 7.7, index: null }, { stage: 'vga', db: null, index: 4 }] })).toEqual({
      stages: [{ stage: 'lna', db: 7.7 }, { stage: 'vga', index: 4 }],
    });
    expect(requestOfApplied({ stages: [{ stage: 'lna', db: null, index: null }] })).toBeNull();
    expect(sameGain({ overallDb: 20 }, { overallDb: 20.0004 })).toBe(true);
    expect(sameGain({ overallDb: 20 }, { overallDb: 20.5 })).toBe(false);
    expect(sameGain({ overallDb: 20 }, { preset: 'p', index: 20 })).toBe(false);
    expect(sameGain(null, undefined)).toBe(true);
  });
});
