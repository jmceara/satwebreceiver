// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import devicesSample from '../../../../tests/data/api/sdr-devices.json';
import { ApiClientError } from '../../api/errors';
import { isSdrDeviceList } from '../../api/guards';
import type {
  ChannelEvent,
  ConfigDocument,
  ConfigField,
  ConfigSchema,
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrDevice,
  SdrDeviceList,
  SdrDevicesChanged,
  SdrRescan,
} from '../../api/types';
import type { SocketSubscriber } from '../../api/socket';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { INTERFACE_MODE_KEY } from '../../shared/interfaceMode';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';

beforeEach(() => {
  window.localStorage.clear();
  // These tests exercise the advanced editors; the simple setup has its own tests.
  window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
});

if (!isSdrDeviceList(devicesSample)) throw new Error('unexpected sample');
const SAMPLE: SdrDeviceList = devicesSample;

const AIRSPY = 'airspy:sn:A74068C82F6B6D5F';
const RTL = 'rtlsdr:sn:00000020';
const MINIMAL = 'simulated:sn:SIM-minimal';

const set = (...values: number[]) => ({ kind: 'list' as const, values });
const range = (min: number, max: number, step: number | null = null) => ({
  kind: 'ranges' as const,
  ranges: [{ min, max, step }],
});

const NO_CHANGES = { frequency: true, sampleRate: false, bandwidth: false, gain: true, agc: true, biasTee: true };

/** Stages and presets, two AGC modes, a Bias-T with limits: the shape an Airspy reports. */
const STAGED: SdrCapabilities = {
  revision: 1,
  frequencies: range(24_000_000, 1_750_000_000),
  sampleRates: set(3_000_000, 6_000_000, 10_000_000),
  bandwidths: null,
  gain: {
    stages: [
      { name: 'lna', scale: { kind: 'decibels', values: range(0, 14, 1) } },
      { name: 'mixer', scale: { kind: 'decibels', values: range(0, 15, 1) } },
      { name: 'vga', scale: { kind: 'index', max: 15 } },
    ],
    overall: null,
    presets: [{ name: 'linearity', maxIndex: 21 }],
  },
  agcModes: ['lna', 'mixer'],
  biasTee: { supported: true, readback: false, voltageMv: 4500, maxCurrentMa: 50, limitations: ['Shared with the LNA port.'] },
  temperatureSensor: false,
  formats: [
    { format: 'cs16', resolutionBits: 12 },
    { format: 'cf32', resolutionBits: null },
  ],
  streamingChanges: NO_CHANGES,
  deviceSettings: [],
};

/** Continuous rate ranges, a bandwidth list, one overall gain list, one AGC choice and a model setting. */
const OVERALL: SdrCapabilities = {
  revision: 1,
  frequencies: range(500_000, 1_766_000_000),
  sampleRates: {
    kind: 'ranges',
    ranges: [
      { min: 225_001, max: 300_000, step: null },
      { min: 900_001, max: 3_200_000, step: null },
    ],
  },
  bandwidths: set(6_000_000),
  gain: { stages: [], overall: set(0, 0.9, 1.4, 2.7), presets: [] },
  agcModes: ['tuner'],
  biasTee: { supported: true, readback: false, voltageMv: null, maxCurrentMa: null, limitations: [] },
  temperatureSensor: false,
  formats: [{ format: 'cu8', resolutionBits: 8 }],
  streamingChanges: NO_CHANGES,
  deviceSettings: [
    { key: 'frequency_correction', label: 'Frequency correction (ppm)', kind: 'integer', min: -100, max: 100, step: 1, choices: [], default: 0 },
    { key: 'offset_tuning', label: 'Offset tuning', kind: 'bool', min: null, max: null, step: null, choices: [], default: false },
  ],
};

/** A receiver with none of the optional features. */
const MINIMAL_CAPS: SdrCapabilities = {
  revision: 1,
  frequencies: range(100_000_000, 200_000_000),
  sampleRates: set(250_000),
  bandwidths: null,
  gain: { stages: [], overall: null, presets: [] },
  agcModes: [],
  biasTee: { supported: false, readback: null, voltageMv: null, maxCurrentMa: null, limitations: [] },
  temperatureSensor: false,
  formats: [{ format: 'cu8', resolutionBits: 8 }],
  streamingChanges: NO_CHANGES,
  deviceSettings: [],
};

function device(id: string, extra: Partial<SdrDevice> = {}): SdrDevice {
  return {
    id,
    driver: id.split(':')[0] ?? 'simulated',
    manufacturer: 'Maker',
    model: `Model of ${id}`,
    serial: '****1234',
    firmware: null,
    simulated: false,
    stableIdentifier: true,
    detected: true,
    configured: false,
    availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
    capabilities: 'unknown',
    ...extra,
  };
}

function listOf(devices: SdrDevice[], extra: Partial<SdrDeviceList> = {}): SdrDeviceList {
  return { revision: 1, lastScan: '2026-11-14T12:00:00.000Z', scanIntervalSeconds: 3, devices, drivers: [], ...extra };
}

function answer(deviceId: string, source: SdrCapabilitiesAnswer['source'], capabilities: SdrCapabilities | null): SdrCapabilitiesAnswer {
  return { device: deviceId, source, observedAt: capabilities === null ? null : '2026-11-14T12:00:00.000Z', capabilities };
}

const SDR_FIELDS: ConfigField[] = [
  {
    key: 'sdr.devices',
    kind: { type: 'sdrDevices' },
    default: {},
    minimum: null,
    maximum: null,
    maxLength: null,
    maxItems: 64,
    unit: null,
    restartRequired: false,
    affectsReception: false,
    environment: null,
    descriptionKey: 'config.sdr.devices',
    secret: false,
    items: {
      key: { kind: 'identifier', choices: null, minimum: null, maximum: null, maxLength: 256, unit: null },
      value: { kind: 'entry', choices: null, minimum: null, maximum: null, maxLength: null, unit: null },
    },
  },
];

const SCHEMA: ConfigSchema = {
  schemaVersion: 1,
  metadataVersion: 2,
  sections: ['general', 'sdr'],
  fields: SDR_FIELDS,
};

interface Options {
  readonly devices?: SdrDeviceList | (() => Promise<SdrDeviceList>);
  readonly stored?: Record<string, unknown>;
  readonly capabilities?: Record<string, SdrCapabilitiesAnswer>;
  readonly probed?: Record<string, SdrCapabilitiesAnswer>;
  readonly rescan?: () => Promise<SdrRescan>;
  readonly saved?: Error;
}

function harness(options: Options = {}) {
  const document: ConfigDocument = {
    revision: '00ab-1',
    restartPending: [],
    settings: { sdr: { devices: options.stored ?? {} } },
  };
  const save = vi.fn<ConfigurationApi['saveConfigSection']>(() =>
    options.saved !== undefined
      ? Promise.reject(options.saved)
      : Promise.resolve({ revision: '00ab-2', changedSections: [], restartPending: [], warnings: [] }),
  );
  const capabilities = vi.fn<ConfigurationApi['getSdrCapabilities']>((id) =>
    Promise.resolve(options.capabilities?.[id] ?? answer(id, 'unknown', null)),
  );
  const probe = vi.fn<ConfigurationApi['probeSdrDevice']>((id) => {
    const probed = options.probed?.[id];
    return probed === undefined ? Promise.reject(new Error('cannot probe')) : Promise.resolve(probed);
  });
  const rescan = vi.fn<ConfigurationApi['rescanSdrDevices']>(
    options.rescan ?? (() => Promise.reject(new Error('no rescan'))),
  );
  const listing = options.devices ?? SAMPLE;
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(document),
    getConfigSchema: () => Promise.resolve(SCHEMA),
    getRestartCapability: () => Promise.resolve({ available: false }),
    validateConfigSection: () => Promise.resolve({ valid: true, issues: [] }),
    saveConfigSection: save,
    requestRestart: () => Promise.resolve({ restarting: true }),
    getPlatform: () => Promise.reject(new Error('unused')),
    getSatellites: () => Promise.reject(new Error('unused')),
    getSdrDevices: typeof listing === 'function' ? listing : () => Promise.resolve(listing),
    rescanSdrDevices: rescan,
    getSdrCapabilities: capabilities,
    probeSdrDevice: probe,
    testRemoteSource: () => Promise.reject(new Error('the remote sources are not tested by this test')),
    getPlugins: () => Promise.reject(new Error('the plugins are not read by this test')),
    getPlugin: () => Promise.reject(new Error('the plugins are not read by this test')),
    getPipelines: () => Promise.reject(new Error('the pipelines are not read by this test')),
    commandPipeline: () => Promise.reject(new Error('the pipelines are not commanded by this test')),
  };
  return { api, save, capabilities, probe, rescan };
}

/** A socket whose `sdr.devices` channel the test feeds. */
function fakeSocket() {
  let subscriber: SocketSubscriber<SdrDevicesChanged> | null = null;
  const socket = {
    subscribe: ((_channel: string, _accept: unknown, next: SocketSubscriber<SdrDevicesChanged>) => {
      subscriber = next;
      return () => {
        subscriber = null;
      };
    }) as never,
  };
  const push = (data: SdrDevicesChanged) => {
    const event: ChannelEvent<SdrDevicesChanged> = { channel: 'sdr.devices', seq: 1, time: '2026-11-14T12:00:01.000Z', dropped: 0, data };
    act(() => {
      subscriber?.onEvent(event);
    });
  };
  return { socket, push };
}

const settle = () =>
  act(async () => {
    for (let step = 0; step < 6; step += 1) await Promise.resolve();
  });

async function open(options: Options = {}, socket = fakeSocket()) {
  const h = harness(options);
  render(
    <TestProviders>
      <ConfigurationPage api={h.api} socket={socket.socket} />
    </TestProviders>,
  );
  await settle();
  fireEvent.click(screen.getByRole('button', { name: 'SDR' }));
  await settle();
  return { ...h, socket };
}

/** The Edit button of the card of a configured device (the detected card of the same device has one too). */
async function editConfigured(id: string) {
  const card = document.querySelector(`[data-device="${id}"]`) as HTMLElement;
  fireEvent.click(within(card).getByRole('button', { name: 'Edit' }));
  await settle();
}

const press = async (name: string | RegExp) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};

/** Confirms a change that affects the reception, when the station asks. */
async function confirmReception() {
  const confirm = screen.queryByRole('dialog', { name: 'Change an option that affects the reception?' });
  if (confirm !== null) {
    fireEvent.click(within(confirm).getByRole('button', { name: 'Save the change' }));
    await settle();
    await settle();
  }
}

/** Saves the receiver dialog (ADR-035: each receiver is saved from its own dialog). */
async function save() {
  const dialog = screen.getAllByRole('dialog').find((candidate) => within(candidate).queryByRole('button', { name: 'Save' }) !== null);
  if (dialog === undefined) throw new Error('no dialog with a Save button');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await settle();
  await settle();
  await confirmReception();
}

/** The entry saved for a device, from the last call of the save. */
function savedEntry(h: { save: ReturnType<typeof vi.fn<ConfigurationApi['saveConfigSection']>> }, id: string): unknown {
  const call = h.save.mock.calls.at(-1);
  const values = call?.[1] as { devices: Record<string, unknown> } | undefined;
  return values?.devices[id];
}

const DEFAULT_ENTRY = {
  connectAtStartup: false,
  reconnect: { enabled: true, initialIntervalMs: 1000, maxIntervalMs: 30000 },
  settings: null,
  biasTee: false,
  recordAtStartup: false,
};

describe('the detected devices', () => {
  it('are listed on entry with their state, masked serial and owner, and file sources are left out', async () => {
    const list = listOf([
      device(AIRSPY, { availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner: { pipeline: 'goes-main' } } }),
      device('file:sn:replay', { model: 'IQ file' }),
      device(RTL, { availability: { state: 'error', lifecycle: 'failed', standardState: 'Error', reason: { code: 'sdr.device_busy', message: 'busy' }, owner: null } }),
    ]);
    await open({ devices: list });
    const cards = screen.getAllByRole('listitem').filter((item) => item.classList.contains('sdr-card'));
    expect(cards).toHaveLength(2);
    const [airspy, rtl] = cards as [HTMLElement, HTMLElement];
    expect(within(airspy).getByText('Running')).toBeInTheDocument();
    expect(within(airspy).getByText('Used by the pipeline goes-main')).toBeInTheDocument();
    expect(within(airspy).getByText('****1234')).toBeInTheDocument();
    expect(within(rtl).getByText('Error')).toBeInTheDocument();
    expect(within(rtl).getByText('The device is open in another program.')).toBeInTheDocument();
    expect(screen.queryByText('IQ file')).not.toBeInTheDocument();
  });

  it('shows what to check when no device is detected', async () => {
    await open({ devices: listOf([]) });
    expect(screen.getByText('No SDR receiver detected')).toBeInTheDocument();
    expect(screen.getByText(/USB cable and port/)).toBeInTheDocument();
    expect(screen.getByText(/Linux: the user that runs the station/)).toBeInTheDocument();
    expect(screen.getByText(/Windows: the receiver uses the WinUSB driver/)).toBeInTheDocument();
    expect(screen.getByText(/docs\/user-guide\/sdr-configuration\.md/)).toBeInTheDocument();
  });

  it('follow the sdr.devices channel without a request', async () => {
    const h = await open({ devices: listOf([device(RTL)]) });
    expect(screen.getByText('Model of rtlsdr:sn:00000020')).toBeInTheDocument();
    h.socket.push({
      ...listOf([device(RTL), device(AIRSPY, { model: 'Airspy Mini' })]),
      event: 'devicesChanged',
      detected: [AIRSPY],
      removed: [],
    });
    expect(screen.getByText('Airspy Mini')).toBeInTheDocument();
    h.socket.push({ ...listOf([device(AIRSPY, { model: 'Airspy Mini' })]), event: 'devicesChanged', detected: [], removed: [RTL] });
    expect(screen.queryByText('Model of rtlsdr:sn:00000020')).not.toBeInTheDocument();
  });
});

describe('Refresh', () => {
  it('is disabled with a progress text while the search runs, then shows what it found', async () => {
    let finish: (value: SdrRescan) => void = () => undefined;
    const h = await open({
      devices: listOf([]),
      rescan: () =>
        new Promise<SdrRescan>((resolve) => {
          finish = resolve;
        }),
    });
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await settle();
    const busy = screen.getByRole('button', { name: 'Searching…' });
    expect(busy).toBeDisabled();
    fireEvent.click(busy);
    expect(h.rescan).toHaveBeenCalledTimes(1);
    await act(async () => {
      finish({ ...listOf([device(AIRSPY, { model: 'Airspy Mini' })]), scan: { added: 1, removed: 0, changed: 0, postponedDrivers: [] } });
      await Promise.resolve();
    });
    await settle();
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeEnabled();
    expect(screen.getByText('Search finished: 1 added, 0 removed.')).toBeInTheDocument();
    expect(screen.getByText('Airspy Mini')).toBeInTheDocument();
  });

  it('says when nothing changed and when a driver was postponed', async () => {
    await open({
      devices: listOf([]),
      rescan: () => Promise.resolve({ ...listOf([]), scan: { added: 0, removed: 0, changed: 0, postponedDrivers: ['airspy'] } }),
    });
    await press('Refresh');
    expect(screen.getByText('Search finished: no change.')).toBeInTheDocument();
    expect(screen.getByText(/The search of airspy was postponed/)).toBeInTheDocument();
  });

  it.each([
    ['api.rescan_in_progress', 'Another search is running. Wait for it to finish.'],
    ['api.rescan_rate_limited', 'A search finished a moment ago. Wait a few seconds and try again.'],
  ])('shows the reason of a refusal (%s)', async (code, message) => {
    await open({
      devices: listOf([]),
      rescan: () =>
        Promise.reject(new ApiClientError({ kind: 'api', code, message: 'refused', status: code.endsWith('limited') ? 429 : 409 })),
    });
    await press('Refresh');
    expect(screen.getByText('The search did not run')).toBeInTheDocument();
    expect(screen.getByText(message)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeEnabled();
  });

  it('shows a failure of the station', async () => {
    await open({ devices: listOf([]), rescan: () => Promise.reject(new Error('down')) });
    await press('Refresh');
    expect(screen.getByText(/The station did not answer/)).toBeInTheDocument();
  });
});

describe('adding a device', () => {
  it('configures a detected device without typing its identifier or any JSON, and saves the expected entry', async () => {
    const h = await open({
      devices: listOf([device(AIRSPY, { model: 'Airspy Mini' })]),
      probed: { [AIRSPY]: answer(AIRSPY, 'probed', STAGED) },
    });
    await press('Configure');
    // The capabilities were unknown and the device is free: the station reads them on its own.
    expect(h.probe).toHaveBeenCalledWith(AIRSPY);
    expect(screen.getByRole('heading', { name: 'Settings of Airspy Mini' })).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: /Device entries/ })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('switch', { name: 'Connect when the station starts' }));
    fireEvent.click(screen.getByRole('switch', { name: 'Apply these settings when the device connects' }));
    await settle();
    await save();
    expect(h.save).toHaveBeenCalledTimes(1);
    expect(savedEntry(h, AIRSPY)).toEqual({
      ...DEFAULT_ENTRY,
      connectAtStartup: true,
      settings: {
        frequencyHz: 1_694_100_000,
        sampleRate: 3_000_000,
        bandwidthHz: null,
        gain: {
          mode: 'stages',
          stages: [
            { stage: 'lna', db: 0 },
            { stage: 'mixer', db: 0 },
            { stage: 'vga', index: 0 },
          ],
        },
        agc: null,
        format: 'cs16',
        deviceSettings: {},
      },
    });
    expect(h.save.mock.calls[0]?.[0]).toBe('sdr');
  });

  it('offers to read the capabilities when they are unknown and the device cannot be probed', async () => {
    await open({
      devices: listOf([device(AIRSPY, { availability: { state: 'owned', lifecycle: 'connected', standardState: 'Stopped', reason: null, owner: null } })]),
    });
    await press('Configure');
    expect(screen.getByText('The capabilities are not known')).toBeInTheDocument();
    expect(screen.getByText(/cannot read it now/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Read from the device' })).not.toBeInTheDocument();
    // The startup and reconnection options still work.
    expect(screen.getByRole('switch', { name: 'Reconnect automatically' })).toBeInTheDocument();
    expect(screen.getByText(/depend on what the receiver supports/)).toBeInTheDocument();
  });

  it('keeps the form usable when the capabilities cannot be read', async () => {
    const h = await open({ devices: listOf([device(AIRSPY)]) });
    await press('Configure');
    expect(screen.getByText('The capabilities could not be read')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('switch', { name: 'Record IQ when the station starts' }));
    await save();
    expect(savedEntry(h, AIRSPY)).toEqual({ ...DEFAULT_ENTRY, recordAtStartup: true });
  });
});

describe('the form generated from the capabilities', () => {
  async function configure(id: string, capabilities: SdrCapabilities) {
    const h = await open({
      devices: listOf([device(id)]),
      capabilities: { [id]: answer(id, 'live', capabilities) },
    });
    await press('Configure');
    fireEvent.click(screen.getByRole('switch', { name: 'Apply these settings when the device connects' }));
    await settle();
    return h;
  }

  it('shows a slider and a number for each gain stage with its unit, range and step, a preset and the AGC modes', async () => {
    const h = await configure(AIRSPY, STAGED);
    const lna = screen.getByRole('textbox', { name: 'Gain of stage lna' });
    expect(screen.getByRole('slider', { name: 'Gain of stage lna' })).toHaveAttribute('step', '1');
    expect(screen.getByRole('slider', { name: 'Gain of stage lna' })).toHaveAttribute('max', '14');
    expect(screen.getAllByText('Accepted: 0 dB–14 dB / 1 dB.').length).toBeGreaterThan(0);
    expect(screen.getByText('From 0 to 15.')).toBeInTheDocument();
    fireEvent.change(lna, { target: { value: '9' } });
    // A value outside the range is not accepted.
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain of stage mixer' }), { target: { value: '99' } });
    expect(screen.getAllByText('Enter a value the receiver accepts.').length).toBeGreaterThan(0);
    await save();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getByText('Complete the marked device settings, or remove the device.')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain of stage mixer' }), { target: { value: '7' } });
    fireEvent.change(screen.getByRole('combobox', { name: 'Gain control' }), { target: { value: 'preset' } });
    fireEvent.change(screen.getByRole('textbox', { name: 'Position in the preset' }), { target: { value: '5' } });
    fireEvent.change(screen.getByRole('combobox', { name: 'Automatic gain control' }), { target: { value: 'mixer' } });
    await save();
    const entry = savedEntry(h, AIRSPY) as { settings: { gain: unknown; agc: unknown } };
    expect(entry.settings.gain).toEqual({ mode: 'preset', name: 'linearity', index: 5 });
    expect(entry.settings.agc).toBe('mixer');
  });

  it('shows a select for a list of gains, a number for continuous rates, the bandwidth list and the model settings', async () => {
    const h = await configure(RTL, OVERALL);
    expect(screen.getByRole('combobox', { name: 'Overall gain' })).toBeInTheDocument();
    expect(screen.getByText(/Accepted: 225,001 S\/s–300,000 S\/s; 900,001 S\/s–3,200,000 S\/s\./)).toBeInTheDocument();
    // The rate starts at the nearest accepted value to 3 MS/s.
    expect(screen.getByRole('textbox', { name: 'Sample rate' })).toHaveValue('3000000');
    fireEvent.change(screen.getByRole('textbox', { name: 'Sample rate' }), { target: { value: '500000' } });
    expect(screen.getByText('Enter a value the receiver accepts.')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('textbox', { name: 'Sample rate' }), { target: { value: '2400000' } });
    fireEvent.change(screen.getByRole('combobox', { name: 'Bandwidth' }), { target: { value: '6000000' } });
    fireEvent.change(screen.getByRole('combobox', { name: 'Overall gain' }), { target: { value: '1.4' } });
    // One AGC mode is a switch.
    fireEvent.click(screen.getByRole('switch', { name: 'Automatic gain control' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Frequency correction (ppm)' }), { target: { value: '-3' } });
    fireEvent.click(screen.getByRole('switch', { name: 'Offset tuning' }));
    await save();
    expect(savedEntry(h, RTL)).toEqual({
      ...DEFAULT_ENTRY,
      settings: {
        frequencyHz: 1_694_100_000,
        sampleRate: 2_400_000,
        bandwidthHz: 6_000_000,
        gain: { mode: 'overall', db: 1.4 },
        agc: 'tuner',
        format: 'cu8',
        deviceSettings: { frequency_correction: -3, offset_tuning: true },
      },
    });
  });

  it('shows Unsupported for each option the receiver does not have, and never hides or simulates it', async () => {
    await configure(MINIMAL, MINIMAL_CAPS);
    expect(screen.getByText(/This receiver does not let the station set the bandwidth\./)).toBeInTheDocument();
    expect(screen.getByText('This receiver has no gain the station can set.')).toBeInTheDocument();
    expect(screen.getByText('This receiver has no automatic gain control.')).toBeInTheDocument();
    expect(screen.getByText('This receiver has no Bias-T that the station can control.')).toBeInTheDocument();
    expect(screen.getAllByText('Unsupported').length).toBeGreaterThanOrEqual(4);
    expect(screen.queryByRole('switch', { name: 'Power the antenna input (Bias-T)' })).not.toBeInTheDocument();
  });

  it('keeps what the form does not edit and the values the receiver does not offer as they are stored', async () => {
    const stored = { connectAtStartup: true, reconnect: { enabled: false, initialIntervalMs: 500, maxIntervalMs: 9000 }, settings: null, biasTee: false, recordAtStartup: false, futureOption: 7 };
    const h = await open({
      devices: listOf([device(RTL)]),
      stored: { [RTL]: stored },
      capabilities: { [RTL]: answer(RTL, 'live', OVERALL) },
    });
    await editConfigured(RTL);
    await save();
    // Untouched, the entry is saved exactly as it was, the option the form does not know included.
    expect(savedEntry(h, RTL)).toEqual(stored);
    await editConfigured(RTL);
    fireEvent.click(screen.getByRole('switch', { name: 'Reconnect automatically' }));
    await save();
    expect(savedEntry(h, RTL)).toEqual({ ...stored, reconnect: { enabled: true, initialIntervalMs: 500, maxIntervalMs: 9000 } });
  });
});

describe('the Bias-T', () => {
  it('asks for confirmation before switching on, and saves the choice only after it', async () => {
    const h = await open({
      devices: listOf([device(AIRSPY)]),
      capabilities: { [AIRSPY]: answer(AIRSPY, 'live', STAGED) },
    });
    await press('Configure');
    const toggle = screen.getByRole('switch', { name: 'Power the antenna input (Bias-T)' });
    expect(screen.getByText('Output: 4.5 V.')).toBeInTheDocument();
    expect(screen.getByText('At most 50 mA.')).toBeInTheDocument();
    expect(screen.getByText('Shared with the LNA port.')).toBeInTheDocument();
    expect(screen.getByText('The state shown is the last one commanded, not a measurement.')).toBeInTheDocument();
    fireEvent.click(toggle);
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'Power the antenna input?' });
    expect(within(dialog).getByText(/can be damaged/)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await settle();
    expect(toggle).not.toBeChecked();
    fireEvent.click(toggle);
    await settle();
    fireEvent.click(within(screen.getByRole('dialog', { name: 'Power the antenna input?' })).getByRole('button', { name: 'Switch it on' }));
    await settle();
    expect(toggle).toBeChecked();
    // Switching off needs no confirmation.
    fireEvent.click(toggle);
    expect(screen.queryByRole('dialog', { name: 'Power the antenna input?' })).not.toBeInTheDocument();
    expect(toggle).not.toBeChecked();
    fireEvent.click(toggle);
    await settle();
    fireEvent.click(within(screen.getByRole('dialog', { name: 'Power the antenna input?' })).getByRole('button', { name: 'Switch it on' }));
    await settle();
    await save();
    expect(savedEntry(h, AIRSPY)).toEqual({ ...DEFAULT_ENTRY, biasTee: true });
  });
});

describe('devices that are not detected', () => {
  const stored = { [AIRSPY]: { ...DEFAULT_ENTRY, connectAtStartup: true } };

  it('are listed as Disconnected and edited with the last known capabilities, labeled as such', async () => {
    const list = listOf([], {});
    list.devices.push(
      device(AIRSPY, {
        detected: false,
        configured: true,
        manufacturer: null,
        model: null,
        availability: { state: 'disconnected', lifecycle: null, standardState: null, reason: null, owner: null },
        capabilities: 'lastKnown',
      }),
    );
    await open({
      devices: list,
      stored,
      capabilities: { [AIRSPY]: answer(AIRSPY, 'lastKnown', STAGED) },
    });
    const card = document.querySelector(`[data-device="${AIRSPY}"]`) as HTMLElement;
    expect(within(card).getByText('Disconnected')).toBeInTheDocument();
    fireEvent.click(within(card).getByRole('button', { name: 'Edit' }));
    await settle();
    expect(screen.getByText('Last known capabilities')).toBeInTheDocument();
    expect(screen.getByText(/The receiver is not open now/)).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Apply these settings when the device connects' })).toBeInTheDocument();
  });

  it('are removed only after a confirmation, and the entry leaves the saved JSON', async () => {
    const h = await open({ devices: listOf([]), stored });
    const card = document.querySelector(`[data-device="${AIRSPY}"]`) as HTMLElement;
    fireEvent.click(within(card).getByRole('button', { name: 'Remove' }));
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'Remove this receiver?' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await settle();
    expect(document.querySelector(`[data-device="${AIRSPY}"]`)).not.toBeNull();
    fireEvent.click(within(card).getByRole('button', { name: 'Remove' }));
    await settle();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    await settle();
    await confirmReception();
    // Removed and saved at once, without the page's Save.
    expect((h.save.mock.calls[0]?.[1] as { devices: unknown }).devices).toEqual({});
    expect(document.querySelector(`[data-device="${AIRSPY}"]`)).toBeNull();
  });
});

describe('the answers of the server', () => {
  it('put each problem on the control that caused it', async () => {
    const problems = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'invalid',
      status: 400,
      errorClass: 'invalid_input',
      fields: [
        { field: `sdr.devices.${RTL}.reconnect.maxIntervalMs`, code: 'config.out_of_range', message: 'Too long.' },
        { field: `sdr.devices.${RTL}.settings.sampleRate`, code: 'config.out_of_range', message: 'Bad rate.' },
      ],
    });
    const stored = {
      [RTL]: {
        ...DEFAULT_ENTRY,
        settings: { frequencyHz: 137_100_000, sampleRate: 2_400_000, bandwidthHz: null, gain: { mode: 'overall', db: 0 }, agc: null, format: 'cu8', deviceSettings: {} },
      },
    };
    const h = await open({
      devices: listOf([device(RTL)]),
      stored,
      capabilities: { [RTL]: answer(RTL, 'live', OVERALL) },
      saved: problems,
    });
    await editConfigured(RTL);
    fireEvent.click(screen.getByRole('switch', { name: 'Connect when the station starts' }));
    await save();
    expect(h.save).toHaveBeenCalledTimes(1);
    const maxWait = screen.getByRole('textbox', { name: 'Longest wait between attempts' });
    // The message of the server is shown by its code, as everywhere in the Configuration module.
    expect(maxWait).toHaveAccessibleDescription(/outside the accepted range/);
    expect(screen.getByRole('textbox', { name: 'Sample rate' })).toHaveAccessibleDescription(/outside the accepted range/);
    // The dialog stays open with the problems, and nothing else was changed.
    expect(screen.getByRole('dialog', { name: /Settings of/ })).toBeInTheDocument();
  });
});

describe('accessibility', () => {
  it('has no automated violation in the device list and the form, in both themes', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const { unmount } = render(
        <TestProviders>
          <ConfigurationPage
            api={
              harness({
                devices: listOf([device(AIRSPY, { model: 'Airspy Mini' })]),
                capabilities: { [AIRSPY]: answer(AIRSPY, 'live', STAGED) },
              }).api
            }
            socket={fakeSocket().socket}
          />
        </TestProviders>,
      );
      await settle();
      fireEvent.click(screen.getByRole('button', { name: 'SDR' }));
      await settle();
      fireEvent.click(screen.getByRole('button', { name: 'Configure' }));
      await settle();
      fireEvent.click(screen.getByRole('switch', { name: 'Apply these settings when the device connects' }));
      await settle();
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
