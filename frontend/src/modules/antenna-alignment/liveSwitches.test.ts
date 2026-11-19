// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { SdrCapabilities, SdrDevice, SdrDeviceStatus, SdrLiveSetting } from '../../api/types';
import { agcRequest, agcSwitchOf, biasTeeSwitchOf } from './liveSwitches';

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

function capabilities(options: { agc?: string[]; bias?: boolean; agcLive?: boolean; biasLive?: boolean } = {}): SdrCapabilities {
  return {
    revision: 1,
    frequencies: { kind: 'ranges', ranges: [{ min: 1, max: 2, step: null }] },
    sampleRates: { kind: 'list', values: [1] },
    bandwidths: null,
    gain: { stages: [], overall: { kind: 'list', values: [0, 10] }, presets: [] },
    agcModes: options.agc ?? ['auto', 'slow'],
    biasTee: { supported: options.bias ?? true, readback: true, voltageMv: null, maxCurrentMa: null, limitations: [] },
    temperatureSensor: false,
    formats: [{ format: 'cu8', resolutionBits: 8 }],
    streamingChanges: { frequency: true, sampleRate: false, bandwidth: false, gain: true, agc: options.agcLive ?? true, biasTee: options.biasLive ?? true },
    deviceSettings: [],
  };
}

function status(agc: string | null = null, bias: boolean | null = false, configured = true): SdrDeviceStatus {
  return {
    device: 'simulated:sn:a',
    state: { lifecycle: 'streaming', standardState: 'Running', reason: null },
    settings: configured ? { frequencyHz: 1, sampleRateSps: 1, bandwidthHz: null, gain: { overallDb: 10 }, agc: { mode: agc } } : null,
    biasTee: { support: 'supported', enabled: bias, provenance: 'read_back', storedChoice: bias },
  };
}

describe('the AGC and Bias-T switches', () => {
  it('say what is not known before the receiver is open and read', () => {
    expect(agcSwitchOf(null, null, null).lock).toBe('noDevice');
    expect(agcSwitchOf(device('detected'), null, capabilities()).lock).toBe('notOpen');
    expect(biasTeeSwitchOf(device(), status(), null)).toEqual({ supported: null, on: null, lock: 'capabilitiesUnknown', pipeline: null });
    expect(agcSwitchOf(device(), status(null, false, false), capabilities()).lock).toBe('notConfigured');
  });

  it('show a feature the unit lacks as unsupported, never as a switch', () => {
    expect(agcSwitchOf(device(), status(), capabilities({ agc: [] })).supported).toBe(false);
    expect(biasTeeSwitchOf(device(), status(), capabilities({ bias: false })).supported).toBe(false);
  });

  it('read the state the device reports', () => {
    expect(agcSwitchOf(device(), status('auto'), capabilities()).on).toBe(true);
    expect(agcSwitchOf(device(), status(null), capabilities()).on).toBe(false);
    expect(biasTeeSwitchOf(device(), status(null, true), capabilities()).on).toBe(true);
    expect(biasTeeSwitchOf(device(), status(null, null), capabilities()).on).toBeNull();
  });

  it('lock for a driver that refuses the change while streaming, and under a pipeline that does not allow it', () => {
    expect(agcSwitchOf(device(), status(), capabilities({ agcLive: false })).lock).toBe('streaming');
    const connected: SdrDeviceStatus = { ...status(), state: { lifecycle: 'connected', standardState: 'Stopped', reason: null } };
    expect(biasTeeSwitchOf(device('connected'), connected, capabilities({ biasLive: false })).lock).toBeNull();
    const owned = device('streaming', { pipeline: 'main', liveSettings: ['gain', 'agc'] });
    expect(agcSwitchOf(owned, status(), capabilities())).toEqual({ supported: true, on: false, lock: null, pipeline: 'main' });
    expect(biasTeeSwitchOf(owned, status(), capabilities()).lock).toBe('pipeline');
    // An older server names no live setting: everything stays locked under the pipeline.
    expect(agcSwitchOf(device('streaming', { pipeline: 'main' }), status(), capabilities()).lock).toBe('pipeline');
  });

  it('switch the AGC on with the first declared mode', () => {
    expect(agcRequest(capabilities(), true)).toEqual({ mode: 'auto' });
    expect(agcRequest(capabilities(), false)).toEqual({ mode: null });
  });
});
