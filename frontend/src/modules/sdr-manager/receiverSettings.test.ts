// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import capabilitiesSample from '../../../../tests/data/api/sdr-capabilities.json';
import type { SdrCapabilities, SdrCapabilitiesAnswer } from '../../api/types';
import { createTranslator } from '../../i18n/translate';
import { visibleGroups, type SettingsGroup } from '../../shared/collection';
import { rowsFromJson } from '../configuration/remoteSources';
import { applyReceiverChanges, biasTurnsOn, placeProblems, receiverSettingsGroups, type ReceiverSettingsInput } from './receiverSettings';

/** The simulated receiver: every gain mode, AGC, Bias-T and two settings of its own (recorded body). */
const SIMULATED = (capabilitiesSample as unknown as SdrCapabilitiesAnswer).capabilities as SdrCapabilities;

const NO_BIAS = { supported: false, readback: null, voltageMv: null, maxCurrentMa: null, limitations: [] };
const STREAMING = { frequency: true, sampleRate: false, bandwidth: false, gain: true, agc: true, biasTee: true };

/**
 * Synthetic capabilities, one per kind of driver the station has: they stand for the shape a driver
 * reports (a list of rates and an overall gain like an RTL-SDR, per-stage gains only like an Airspy,
 * nothing settable at all), not for measurements of a model.
 */
const RTL_LIKE: SdrCapabilities = {
  revision: 1,
  frequencies: { kind: 'ranges', ranges: [{ min: 24_000_000, max: 1_766_000_000, step: null }] },
  sampleRates: { kind: 'list', values: [1_024_000, 2_048_000, 2_400_000] },
  bandwidths: null,
  gain: { stages: [], overall: { kind: 'list', values: [0, 9.7, 19.7, 49.6] }, presets: [] },
  agcModes: ['auto'],
  biasTee: { supported: true, readback: false, voltageMv: 4500, maxCurrentMa: 180, limitations: [] },
  temperatureSensor: false,
  formats: [{ format: 'cu8', resolutionBits: 8 }],
  streamingChanges: STREAMING,
  deviceSettings: [],
};
const STAGES_ONLY: SdrCapabilities = {
  ...RTL_LIKE,
  sampleRates: { kind: 'list', values: [3_000_000, 6_000_000] },
  bandwidths: { kind: 'list', values: [1_500_000, 5_000_000] },
  gain: {
    stages: [
      { name: 'LNA', scale: { kind: 'index', max: 14 } },
      { name: 'MIX', scale: { kind: 'index', max: 15 } },
    ],
    overall: null,
    presets: [],
  },
  agcModes: [],
  biasTee: NO_BIAS,
  formats: [
    { format: 'cs16', resolutionBits: 12 },
    { format: 'cf32', resolutionBits: null },
  ],
};
const BARE: SdrCapabilities = {
  ...RTL_LIKE,
  gain: { stages: [], overall: null, presets: [] },
  agcModes: [],
  biasTee: NO_BIAS,
};

const TEXT = { t: createTranslator({ language: 'en', development: false }).t, formatNumber: (value: number) => String(value) };
const ID = 'rtlsdr:sn:0042';
const OPTIONS = { devices: 'devices', remotes: 'remoteSources' };
const ENTRY = {
  connectAtStartup: false,
  reconnect: { enabled: true, initialIntervalMs: 1000, maxIntervalMs: 30000 },
  settings: { frequencyHz: 137_100_000, sampleRate: 2_400_000, bandwidthHz: null, gain: { mode: 'overall', db: 19.7 }, agc: null, format: 'cu8', deviceSettings: {} },
  biasTee: false,
  recordAtStartup: false,
};
const SOURCES = [
  {
    id: 'shed',
    name: 'Shed',
    protocol: 'spyserver',
    host: 'pi.lan',
    port: 5555,
    connectTimeoutMs: 5000,
    inactivityTimeoutMs: 5000,
    reconnect: { enabled: true, initialIntervalMs: 2000, maxIntervalMs: 60000 },
    options: { 'spyserver.format': 'cs16' },
  },
];

function input(capabilities: SdrCapabilities | null, extra: Partial<ReceiverSettingsInput> = {}): ReceiverSettingsInput {
  return { deviceId: ID, entries: { [ID]: ENTRY }, remotes: [], remoteIndex: -1, capabilities, needs: null, ...extra };
}

const options = (groups: readonly SettingsGroup[]) => groups.flatMap((group) => group.fields.map((field) => field.option));
const field = (groups: readonly SettingsGroup[], option: string) =>
  groups.flatMap((group) => group.fields).find((candidate) => candidate.option === option);

describe('the settings of a receiver in groups', () => {
  it.each([
    ['simulated (every gain mode)', SIMULATED],
    ['RTL-SDR like (rate list, overall gain)', RTL_LIKE],
    ['Airspy like (stages only)', STAGES_ONLY],
    ['nothing settable', BARE],
    ['capabilities not known', null],
  ] as const)('puts every field in exactly one group: %s', (_, capabilities) => {
    const groups = receiverSettingsGroups(input(capabilities), TEXT);
    const all = options(groups);
    // The bandwidth of a range is a choice and its value; every other option is one field.
    expect(new Set(all).size).toBe(all.length);
    for (const group of groups) expect(['connection', 'reception', 'calibration']).toContain(group.id);
    expect(field(groups, 'device:connectAtStartup')).toBeDefined();
  });

  it('waits for the capabilities for the receiver settings', () => {
    const groups = receiverSettingsGroups(input(null), TEXT);
    expect(groups.map((group) => group.id)).toEqual(['connection']);
  });

  it('keeps the sample rate, the stages and the settings of a model to the Advanced mode', () => {
    const groups = receiverSettingsGroups(input(SIMULATED), TEXT);
    expect(field(groups, 'device:settings.sampleRate')?.mode).toBe('advanced');
    expect(field(groups, 'device:settings.gain.stages.lna')?.mode).toBe('advanced');
    expect(field(groups, 'device:settings.deviceSettings.ppm')?.mode).toBe('advanced');
    expect(field(groups, 'device:settings.frequencyHz')?.mode).toBe('simple');
    const simple = visibleGroups(groups, 'simple');
    expect(options(simple.groups)).not.toContain('device:settings.sampleRate');
    expect(simple.hidden).toBeGreaterThan(0);
    // The settings of the model are the calibration group, and the Simple mode has none of them.
    expect(simple.groups.map((group) => group.id)).not.toContain('calibration');
  });

  it('keeps a value the driver fixes as a fact, and says what the receiver does not have', () => {
    const groups = receiverSettingsGroups(input(BARE), TEXT);
    const format = field(groups, 'device:settings.format');
    expect(format?.control).toEqual({ type: 'choice', choices: [{ value: '', label: 'cu8 (8 bits)' }] });
    expect(field(groups, 'device:settings.bandwidthHz')?.control).toEqual({ type: 'choice', choices: [{ value: '', label: 'Unsupported' }] });
    expect(field(groups, 'device:settings.gain')?.control).toEqual({ type: 'choice', choices: [{ value: '', label: 'Unsupported' }] });
    expect(field(groups, 'device:biasTee')).toBeUndefined();
  });

  it('offers a stored Bias-T choice for switching off when the receiver reports none', () => {
    const groups = receiverSettingsGroups(input(BARE, { entries: { [ID]: { ...ENTRY, biasTee: true } } }), TEXT);
    expect(field(groups, 'device:biasTee')?.help).toMatch(/receiver reports none/);
  });

  it('shows the fields of the chosen gain mode only', () => {
    const groups = receiverSettingsGroups(input(SIMULATED), TEXT);
    expect(field(groups, 'device:settings.gain.db')?.shownWhen).toEqual({ option: 'device:settings.gain.mode', values: ['overall'] });
    expect(field(groups, 'device:settings.gain.stages.vga')?.shownWhen).toEqual({ option: 'device:settings.gain.mode', values: ['stages'] });
    const shown = visibleGroups(groups, 'advanced');
    expect(options(shown.groups)).toContain('device:settings.gain.db');
    expect(options(shown.groups)).not.toContain('device:settings.gain.stages.vga');
  });

  it('checks a value against what the receiver accepts', () => {
    const groups = receiverSettingsGroups(input(RTL_LIKE), TEXT);
    const frequency = field(groups, 'device:settings.frequencyHz');
    expect(frequency?.value).toBe(137.1);
    expect(frequency?.check?.(137.9)).toBeUndefined();
    expect(frequency?.check?.(5)).toBe('Enter a value the receiver accepts.');
    expect(field(groups, 'device:reconnect.maxIntervalMs')?.check?.(50)).toMatch(/whole number/);
  });

  it('marks the rate the receptions need in the choices, and says it in the help', () => {
    const needs = { receptions: ['goes'], minSampleRate: 2_000_000, minBandwidthHz: null, unknownPlugins: [] };
    const groups = receiverSettingsGroups(input(RTL_LIKE, { needs }), TEXT);
    const rate = field(groups, 'device:settings.sampleRate');
    expect(rate?.control.type === 'choice' && rate.control.choices.map((choice) => choice.label)).toContain('2048000 S/s (suggested)');
    expect(rate?.help).toMatch(/goes/);
  });
});

describe('the changes of a receiver as the dialog saved them', () => {
  it('replaces this entry only, the frequency typed in megahertz', () => {
    const other = { ...ENTRY, connectAtStartup: true };
    const result = applyReceiverChanges(input(RTL_LIKE, { entries: { [ID]: ENTRY, other } }), OPTIONS, {
      'device:settings.frequencyHz': 137.9125,
    });
    expect(result.ok).toBe(true);
    const devices = (result.ok ? result.changes['devices'] : null) as Record<string, { settings: { frequencyHz: number } }>;
    expect(devices[ID]?.settings.frequencyHz).toBe(137_912_500);
    expect(devices['other']).toBe(other);
    expect(result.ok && result.changes['remoteSources']).toBeUndefined();
  });

  it('starts the gain of another mode from the lowest values, with the stages changed', () => {
    const result = applyReceiverChanges(input(STAGES_ONLY), OPTIONS, { 'device:settings.gain.stages.MIX': 7 });
    const devices = (result.ok ? result.changes['devices'] : null) as Record<string, { settings: { gain: unknown } }>;
    expect(devices[ID]?.settings.gain).toEqual({ mode: 'stages', stages: [{ stage: 'LNA', index: 0 }, { stage: 'MIX', index: 7 }] });
  });

  it('leaves the bandwidth to the driver, or sets it', () => {
    const ranges = { ...SIMULATED };
    const set = applyReceiverChanges(input(ranges), OPTIONS, { 'device:settings.bandwidthMode': 'set', 'device:settings.bandwidthHz': 500_000 });
    const left = applyReceiverChanges(input(ranges), OPTIONS, { 'device:settings.bandwidthMode': 'driver' });
    const bandwidth = (result: typeof set) =>
      ((result.ok ? result.changes['devices'] : null) as Record<string, { settings: { bandwidthHz: number | null } }>)[ID]?.settings.bandwidthHz;
    expect(bandwidth(set)).toBe(500_000);
    expect(bandwidth(left)).toBeNull();
  });

  it('forgets the receiver settings when Apply is switched off, and starts them when it is switched on', () => {
    const off = applyReceiverChanges(input(RTL_LIKE), OPTIONS, { 'device:settings': false });
    expect(((off.ok ? off.changes['devices'] : null) as Record<string, { settings: unknown }>)[ID]?.settings).toBeNull();
    const fresh = input(RTL_LIKE, { entries: { [ID]: { ...ENTRY, settings: null } } });
    const on = applyReceiverChanges(fresh, OPTIONS, { 'device:settings': true });
    expect(((on.ok ? on.changes['devices'] : null) as Record<string, { settings: { sampleRate: number } }>)[ID]?.settings.sampleRate).toBe(2_400_000);
  });

  it('asks first when the Bias-T is switched on', () => {
    expect(biasTurnsOn({ 'device:biasTee': true })).toBe(true);
    expect(biasTurnsOn({ 'device:biasTee': false })).toBe(false);
  });

  it('changes the row of a remote source, and drops the receiver settings of the old protocol', () => {
    const remoteId = 'spyserver:net:shed';
    const base = input(RTL_LIKE, { deviceId: remoteId, entries: { [remoteId]: ENTRY }, remotes: rowsFromJson(SOURCES), remoteIndex: 0 });
    const host = applyReceiverChanges(base, OPTIONS, { 'remote:host': 'shed.lan', 'remote:connectTimeoutS': 2.5 });
    const rows = (host.ok ? host.changes['remoteSources'] : null) as { host: string; port: number; connectTimeoutMs: number }[];
    expect(rows[0]).toMatchObject({ host: 'shed.lan', port: 5555, connectTimeoutMs: 2500 });
    const protocol = applyReceiverChanges(base, OPTIONS, { 'remote:protocol': 'rtltcp', 'device:connectAtStartup': true });
    // The port at the default of the old protocol follows the new one.
    expect(((protocol.ok ? protocol.changes['remoteSources'] : null) as { port: number }[])[0]?.port).toBe(1234);
    expect(protocol.ok && protocol.changes['devices']).toEqual({});
  });

  it('refuses a row that cannot be read', () => {
    const base = input(null, { deviceId: 'spyserver:net:shed', remotes: rowsFromJson(SOURCES), remoteIndex: 0 });
    expect(applyReceiverChanges(base, OPTIONS, { 'remote:host': ' ' })).toEqual({ ok: false, reason: 'missingHost' });
  });
});

describe('the problems of the server on the fields', () => {
  it('puts each problem on the field that edits it, the others as text', () => {
    const remoteId = 'spyserver:net:shed';
    const base = input(SIMULATED, { deviceId: remoteId, entries: { [remoteId]: ENTRY }, remotes: rowsFromJson(SOURCES), remoteIndex: 0 });
    const groups = receiverSettingsGroups(base, TEXT);
    const placed = placeProblems(
      {
        'sdr.devices': {
          [`${remoteId}.settings.gain.stages[1]`]: 'Bad stage.',
          [`${remoteId}.reconnect.maxIntervalMs`]: 'Too long.',
          [`${remoteId}.settings.unknownThing`]: 'Somewhere.',
          'other.settings.sampleRate': 'Not this one.',
        },
        'sdr.remoteSources': { '0.options.spyserver.format': 'Bad format.', '0.connectTimeoutMs': 'Too short.' },
        'sdr.scanIntervalSeconds': { '': 'Elsewhere.' },
      },
      base,
      OPTIONS,
      options(groups),
    );
    expect(placed.details['device:settings.gain.stages.vga']).toEqual({ '': 'Bad stage.' });
    expect(placed.details['device:reconnect.maxIntervalMs']).toEqual({ '': 'Too long.' });
    expect(placed.details['remote:format']).toEqual({ '': 'Bad format.' });
    expect(placed.details['remote:connectTimeoutS']).toEqual({ '': 'Too short.' });
    // A path under the receiver settings with no field of its own goes to the nearest field above it.
    expect(placed.details['device:settings']).toEqual({ '': 'Somewhere.' });
    expect(placed.rest).toEqual(['Elsewhere.']);
  });
});
