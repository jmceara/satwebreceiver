// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { SdrDevice } from '../../api/types';
import {
  AIRSPY_CAPABILITIES,
  AIRSPY_DEVICE,
  AIRSPY_ID,
  DRIVERS,
  GOES_18,
  GOES_19,
  GOES_PLUGIN,
  OTHER_SATELLITE,
  RTL_CAPABILITIES,
  RTL_DEVICE,
  RTL_ID,
  SLOW_CAPABILITIES,
  device,
} from '../../test/simpleSetupFixtures';
import { rowsFromJson } from './pipelineInstances';
import {
  derive,
  generateName,
  isAdvancedOnly,
  lowestAtOrAbove,
  receiverBlock,
  satelliteChoices,
  startingGain,
  unsupportedDrivers,
  type SatelliteChoice,
  type SetupInput,
} from './simpleSetup';

const GOES: SatelliteChoice = { view: GOES_19, plugin: GOES_PLUGIN };

function input(overrides: Partial<SetupInput> = {}): SetupInput {
  return {
    device: RTL_DEVICE,
    capabilities: RTL_CAPABILITIES,
    entries: {},
    satellite: GOES,
    pipeline: 'goes-hrit-reception',
    instanceNames: [],
    nameMaxLength: 64,
    biasTee: false,
    ...overrides,
  };
}

function derived(overrides: Partial<SetupInput> = {}) {
  const result = derive(input(overrides));
  if (!result.ok) throw new Error(`refused: ${JSON.stringify(result.refusal)}`);
  return result.value;
}

describe('the plugin and the satellite', () => {
  it('offers the satellites an available plugin supports, each with the plugin that serves it', () => {
    const choices = satelliteChoices([GOES_19, GOES_18, OTHER_SATELLITE], [GOES_PLUGIN]);
    expect(choices.map((choice) => choice.view.profile.id)).toEqual(['goes-19', 'goes-18']);
    expect(choices.every((choice) => choice.plugin.id === 'goes-hrit')).toBe(true);
    // Nothing supports the satellite: nothing is offered.
    expect(satelliteChoices([GOES_19], [])).toEqual([]);
  });

  it('chooses the plugin from the satellite and the first pipeline it declares', () => {
    const value = derived();
    expect(value.plugin).toBe('goes-hrit');
    expect(value.instance).toMatchObject({ plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', satellite: 'goes-19' });
  });

  it('refuses a plugin with no pipeline and a profile with no transmission for the protocol', () => {
    expect(derive(input({ pipeline: '' }))).toEqual({ ok: false, refusal: { kind: 'noPipeline' } });
    const other = { ...GOES_PLUGIN, protocol: 'other-protocol' };
    expect(derive(input({ satellite: { view: GOES_19, plugin: other } }))).toEqual({
      ok: false,
      refusal: { kind: 'noTransmission', protocol: 'other-protocol' },
    });
  });
});

describe('the name', () => {
  it('is the satellite and the driver, then -2, -3 when taken', () => {
    expect(generateName('goes-19', 'rtlsdr', [])).toBe('goes-19-rtlsdr');
    expect(generateName('goes-19', 'rtlsdr', ['goes-19-rtlsdr'])).toBe('goes-19-rtlsdr-2');
    expect(generateName('goes-19', 'rtlsdr', ['goes-19-rtlsdr', 'goes-19-rtlsdr-2'])).toBe('goes-19-rtlsdr-3');
    // Another reception does not take the name.
    expect(generateName('goes-19', 'rtlsdr', ['goes-18-rtlsdr'])).toBe('goes-19-rtlsdr');
  });

  it('is always a valid identifier within the length limit, shortening the base and never the suffix', () => {
    const valid = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/;
    expect(generateName('GOES 19!', 'RTL_SDR', [])).toBe('goes-19-rtl-sdr');
    const long = generateName('a'.repeat(80), 'driver', []);
    expect(long.length).toBeLessThanOrEqual(64);
    expect(long).toMatch(valid);
    const taken = [long];
    const second = generateName('a'.repeat(80), 'driver', taken, 20);
    expect(second.length).toBeLessThanOrEqual(20);
    const third = generateName('a'.repeat(80), 'driver', [second], 20);
    expect(third.endsWith('-2')).toBe(true);
    expect(third.length).toBeLessThanOrEqual(20);
    expect(third).toMatch(valid);
    expect(generateName('---', '', [])).toBe('reception');
  });
});

describe('the sample rate', () => {
  it('is the lowest the receiver supports at or above the pipeline minimum', () => {
    // A list: the lowest value that is not below the minimum.
    expect(lowestAtOrAbove({ kind: 'list', values: [6_000_000, 3_000_000, 1_000_000] }, 1_854_000)).toBe(3_000_000);
    // Ranges: the minimum itself when a range holds it, else the start of the next range.
    expect(lowestAtOrAbove(RTL_CAPABILITIES.sampleRates, 1_854_000)).toBe(1_854_000);
    expect(lowestAtOrAbove(RTL_CAPABILITIES.sampleRates, 300_001)).toBe(900_001);
    // A stepped range moves up to the next step, never down.
    expect(lowestAtOrAbove({ kind: 'ranges', ranges: [{ min: 1_000_000, max: 4_000_000, step: 500_000 }] }, 1_854_000)).toBe(2_000_000);
    expect(lowestAtOrAbove({ kind: 'list', values: [1_000_000] }, 1_854_000)).toBeNull();
  });

  it('is written to the new entry for the RTL-SDR and the Airspy', () => {
    expect(derived().sampleRate).toBe(1_854_000);
    expect(derived({ device: AIRSPY_DEVICE, capabilities: AIRSPY_CAPABILITIES }).sampleRate).toBe(3_000_000);
  });

  it('refuses a receiver below the minimum, with the numbers', () => {
    expect(derive(input({ capabilities: SLOW_CAPABILITIES }))).toEqual({
      ok: false,
      refusal: { kind: 'sampleRate', required: 1_854_000, highest: 1_800_000 },
    });
  });

  it('refuses a receiver whose widest bandwidth is below the minimum', () => {
    const narrow = { ...RTL_CAPABILITIES, bandwidths: { kind: 'list' as const, values: [600_000] } };
    expect(derive(input({ capabilities: narrow }))).toEqual({
      ok: false,
      refusal: { kind: 'bandwidth', required: 1_200_000, highest: 600_000 },
    });
  });

  it('refuses a receiver that cannot tune to the satellite', () => {
    const low = { ...RTL_CAPABILITIES, frequencies: { kind: 'ranges' as const, ranges: [{ min: 24_000_000, max: 1_000_000_000, step: null }] } };
    expect(derive(input({ capabilities: low }))).toEqual({
      ok: false,
      refusal: { kind: 'frequency', frequencyHz: 1_694_100_000, lowest: 24_000_000, highest: 1_000_000_000 },
    });
  });

  it('is not guessed when the capabilities are not known', () => {
    expect(derive(input({ capabilities: null }))).toEqual({ ok: false, refusal: { kind: 'capabilitiesUnknown' } });
  });
});

describe('the receiver entry', () => {
  it('is added with the frequency of the satellite, the lowest rate, a starting gain and no Bias-T', () => {
    const value = derived();
    expect(value.receiverWritten).toBe('added');
    expect(value.biasTee).toBe(false);
    const entry = (value.devices as Record<string, Record<string, unknown>>)[RTL_ID] as Record<string, unknown>;
    expect(entry).toMatchObject({ connectAtStartup: true, biasTee: false, recordAtStartup: false });
    expect(entry['settings']).toMatchObject({
      frequencyHz: 1_694_100_000,
      sampleRate: 1_854_000,
      bandwidthHz: null,
      agc: null,
      format: 'cu8',
      gain: { mode: 'overall', db: expect.any(Number) as number },
    });
  });

  it('never switches the Bias-T on unless the operator chose it', () => {
    for (const capabilities of [RTL_CAPABILITIES, AIRSPY_CAPABILITIES]) {
      const value = derived({ capabilities });
      expect(value.biasTee).toBe(false);
      expect(JSON.stringify(value.devices)).not.toContain('"biasTee":true');
    }
    const on = derived({ biasTee: true });
    expect((on.devices as Record<string, Record<string, unknown>>)[RTL_ID]?.['biasTee']).toBe(true);
  });

  it('does not overwrite an entry that has receiver settings', () => {
    const existing = {
      connectAtStartup: false,
      reconnect: { enabled: false, initialIntervalMs: 2_000, maxIntervalMs: 9_000 },
      settings: {
        frequencyHz: 1_700_000_000,
        sampleRate: 2_400_000,
        bandwidthHz: null,
        gain: { mode: 'overall', db: 30 },
        agc: null,
        format: 'cu8',
        deviceSettings: {},
      },
      biasTee: false,
      recordAtStartup: true,
    };
    const value = derived({ entries: { [RTL_ID]: existing } });
    expect(value.receiverWritten).toBe('unchanged');
    // Nothing to save for the receiver: the section is not touched.
    expect(value.devices).toBeNull();
    expect(value.sampleRate).toBe(2_400_000);
    // Other entries stay in the document when the Bias-T choice changes.
    const other = { connectAtStartup: false };
    const changed = derived({ entries: { [RTL_ID]: existing, other }, biasTee: true });
    const devices = changed.devices as Record<string, Record<string, unknown>>;
    expect(devices['other']).toBe(other);
    expect(devices[RTL_ID]).toMatchObject({ biasTee: true, recordAtStartup: true, reconnect: { enabled: false } });
    expect(devices[RTL_ID]?.['settings']).toMatchObject({ sampleRate: 2_400_000, frequencyHz: 1_700_000_000 });
  });

  it('refuses an existing entry whose stored numbers cannot meet the minimum', () => {
    const slow = { settings: { sampleRate: 1_024_000, bandwidthHz: null } };
    expect(derive(input({ entries: { [RTL_ID]: slow } }))).toEqual({
      ok: false,
      refusal: { kind: 'configuredSampleRate', required: 1_854_000, configured: 1_024_000 },
    });
    const narrow = { settings: { sampleRate: 3_000_000, bandwidthHz: 500_000 } };
    expect(derive(input({ entries: { [RTL_ID]: narrow } }))).toEqual({
      ok: false,
      refusal: { kind: 'configuredBandwidth', required: 1_200_000, configured: 500_000 },
    });
  });

  it('fills in the settings of an entry that has none and keeps its other options', () => {
    const bare = { connectAtStartup: false, recordAtStartup: true, settings: null, biasTee: false, extraOption: 7 };
    const value = derived({ entries: { [RTL_ID]: bare } });
    expect(value.receiverWritten).toBe('completed');
    const entry = (value.devices as Record<string, Record<string, unknown>>)[RTL_ID] as Record<string, unknown>;
    expect(entry).toMatchObject({ connectAtStartup: false, recordAtStartup: true, extraOption: 7 });
    expect(entry['settings']).toMatchObject({ sampleRate: 1_854_000 });
  });
});

describe('the starting gain', () => {
  it('is the middle of the range, never the lowest or the highest value', () => {
    expect(startingGain(RTL_CAPABILITIES.gain)).toEqual({ mode: 'overall', db: 25.4 });
    expect(startingGain({ stages: [], overall: { kind: 'ranges', ranges: [{ min: 0, max: 40, step: 0.5 }] }, presets: [] })).toEqual({
      mode: 'overall',
      db: 20,
    });
  });

  it('is the sensitivity preset at the level of the reference captures when the receiver has presets', () => {
    expect(startingGain(AIRSPY_CAPABILITIES.gain)).toEqual({ mode: 'preset', name: 'sensitivity', index: 15 });
    expect(startingGain({ stages: [], overall: null, presets: [{ name: 'only', maxIndex: 10 }] })).toEqual({
      mode: 'preset',
      name: 'only',
      index: 10,
    });
  });

  it('puts each stage at the middle of its scale when there is nothing simpler, and says so when there is no gain', () => {
    expect(
      startingGain({
        stages: [
          { name: 'lna', scale: { kind: 'index', max: 14 } },
          { name: 'if', scale: { kind: 'decibels', values: { kind: 'ranges', ranges: [{ min: 0, max: 40, step: 1 }] } } },
        ],
        overall: null,
        presets: [],
      }),
    ).toEqual({
      mode: 'stages',
      stages: [
        { stage: 'lna', unit: 'index', value: 7 },
        { stage: 'if', unit: 'db', value: 20 },
      ],
    });
    expect(startingGain({ stages: [], overall: null, presets: [] })).toEqual({ mode: 'overall', db: null });
  });
});

describe('the receiver list', () => {
  it('blocks a receiver whose driver is not built in, with its standard state', () => {
    const soapy = device('soapysdr:sn:1', 'soapysdr', 'HackRF One');
    expect(receiverBlock(soapy, DRIVERS)).toEqual({ kind: 'driver', state: 'Unsupported' });
    expect(receiverBlock(RTL_DEVICE, DRIVERS)).toBeNull();
    expect(unsupportedDrivers(DRIVERS).map((driver) => driver.id)).toEqual(['soapysdr']);
  });

  it('blocks a receiver that is not detected, failed or in use, and names the reception that owns it', () => {
    const base = (availability: Partial<SdrDevice['availability']>, extra: Partial<SdrDevice> = {}): SdrDevice => ({
      ...RTL_DEVICE,
      ...extra,
      availability: { ...RTL_DEVICE.availability, ...availability },
    });
    expect(receiverBlock(base({}, { detected: false }), DRIVERS)).toEqual({ kind: 'notDetected' });
    expect(receiverBlock(base({ state: 'error' }), DRIVERS)).toEqual({ kind: 'error' });
    expect(receiverBlock(base({ state: 'owned', owner: { pipeline: 'goes-19-rtlsdr' } }), DRIVERS)).toEqual({
      kind: 'inUse',
      pipeline: 'goes-19-rtlsdr',
    });
  });
});

describe('the receptions already declared', () => {
  const instance = (extra: Record<string, unknown>) => ({
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: { device: AIRSPY_ID },
    satellite: 'goes-19',
    parameters: {},
    autostart: true,
    ...extra,
  });

  it('are advanced-only when they use a non-default parameter or a playback file', () => {
    const rows = rowsFromJson({
      plain: instance({}),
      tuned: instance({ parameters: { demod: { loop_bandwidth: 0.01 } } }),
      emptyStage: instance({ parameters: { demod: {} } }),
      file: instance({ source: { file: 'goes.raw' } }),
    });
    expect(Object.fromEntries(rows.map((row) => [row.name, isAdvancedOnly(row)]))).toEqual({
      plain: false,
      tuned: true,
      emptyStage: false,
      file: true,
    });
  });
});
