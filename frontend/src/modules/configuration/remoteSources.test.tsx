// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { ApiClientError } from '../../api/errors';
import { isConfigSchema } from '../../api/guards';
import type { ConfigDocument, ConfigField, ConfigSchema, SdrCapabilities, SdrRemoteTest } from '../../api/types';
import { GOES_PLUGIN } from '../../test/simpleSetupFixtures';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { INTERFACE_MODE_KEY } from '../../shared/interfaceMode';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';
import { editorOf, fromDraft, toDraft } from './fieldModel';
import {
  emptyRow,
  estimateBitsPerSecond,
  parsePort,
  parseSeconds,
  rowProblem,
  rowsFromJson,
  rowsToJson,
} from './remoteSources';

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
});

if (!isConfigSchema(schemaSample)) throw new Error('unexpected sample');
/** The metadata the backend serves (`tests/data/api/config-schema.json`, checked by its contract test). */
const REMOTE = schemaSample.fields.find((field) => field.key === 'sdr.remoteSources') as ConfigField;
const DEVICES = schemaSample.fields.find((field) => field.key === 'sdr.devices') as ConfigField;

/** What a SpyServer streaming 8-bit reports: the one format of its connection and its decimated rates. */
const SPY_CAPS: SdrCapabilities = {
  revision: 1,
  frequencies: { kind: 'ranges', ranges: [{ min: 24_000_000, max: 1_800_000_000, step: null }] },
  sampleRates: { kind: 'list', values: [1_200_000, 2_400_000] },
  bandwidths: null,
  gain: { stages: [], overall: { kind: 'list', values: [0, 10, 20] }, presets: [] },
  agcModes: [],
  biasTee: { supported: false, readback: null, voltageMv: null, maxCurrentMa: null, limitations: [] },
  temperatureSensor: false,
  formats: [{ format: 'cu8', resolutionBits: 8 }],
  streamingChanges: { frequency: true, sampleRate: false, bandwidth: false, gain: true, agc: false, biasTee: false },
  deviceSettings: [],
};

const STORED = [
  {
    id: 'shed',
    name: 'Shed receiver',
    protocol: 'rtltcp',
    host: 'pi.lan',
    port: 1234,
    connectTimeoutMs: 5000,
    inactivityTimeoutMs: 5000,
    reconnect: { enabled: true, initialIntervalMs: 2000, maxIntervalMs: 60000 },
    options: { 'rtltcp.biasTeeFork': false },
  },
];

interface Options {
  readonly stored?: unknown;
  /** `sdr.devices`: with it the schema has the device entries too (the Advanced editor of the receivers). */
  readonly devices?: Record<string, unknown>;
  readonly capabilities?: SdrCapabilities;
  /** `pipelines.instances`: the receptions that use the receivers (task 296). */
  readonly instances?: Record<string, unknown>;
  readonly saved?: Error;
  readonly test?: () => Promise<SdrRemoteTest>;
}

function harness(options: Options = {}) {
  const withDevices = options.devices !== undefined;
  const schema: ConfigSchema = { ...schemaSample, sections: ['sdr'], fields: withDevices ? [DEVICES, REMOTE] : [REMOTE] };
  const document: ConfigDocument = {
    revision: '00ab-1',
    restartPending: [],
    settings: {
      sdr: { remoteSources: options.stored ?? [], ...(withDevices ? { devices: options.devices } : {}) },
      ...(options.instances === undefined ? {} : { pipelines: { instances: options.instances } }),
    },
  };
  const save = vi.fn<ConfigurationApi['saveConfigSection']>(() =>
    options.saved !== undefined
      ? Promise.reject(options.saved)
      : Promise.resolve({ revision: '00ab-2', changedSections: [], restartPending: [], warnings: [] }),
  );
  const test = vi.fn<ConfigurationApi['testRemoteSource']>(options.test ?? (() => Promise.reject(new Error('not expected'))));
  const unused = () => Promise.reject(new Error('unused'));
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(document),
    getConfigSchema: () => Promise.resolve(schema),
    getRestartCapability: () => Promise.resolve({ available: false }),
    validateConfigSection: () => Promise.resolve({ valid: true, issues: [] }),
    saveConfigSection: save,
    requestRestart: () => Promise.resolve({ restarting: true }),
    getPlatform: unused,
    getSatellites: unused,
    getSdrDevices: unused,
    rescanSdrDevices: unused,
    getSdrCapabilities: (id) =>
      options.capabilities === undefined
        ? unused()
        : Promise.resolve({ device: id, source: 'lastKnown' as const, observedAt: '2026-11-22T12:00:00.000Z', capabilities: options.capabilities }),
    probeSdrDevice: unused,
    testRemoteSource: test,
    getPlugins: () =>
      Promise.resolve({
        contract: '1.0',
        plugins: [{ position: 0, id: 'goes-hrit', name: 'GOES-R HRIT', protocol: 'goes-hrit', version: '0.1.0', state: 'available' as const, reasons: [] }],
      }),
    getPlugin: (id) =>
      Promise.resolve({ position: 0, id, name: 'GOES-R HRIT', protocol: 'goes-hrit', version: '0.1.0', state: 'available' as const, reasons: [], metadata: GOES_PLUGIN }),
    getPipelines: unused,
    commandPipeline: unused,
  };
  return { api, save, test };
}

const settle = () =>
  act(async () => {
    for (let step = 0; step < 6; step += 1) await Promise.resolve();
  });

async function open(options: Options = {}) {
  const h = harness(options);
  const socket = { subscribe: (() => () => undefined) as never };
  render(
    <TestProviders>
      <ConfigurationPage api={h.api} socket={socket} />
    </TestProviders>,
  );
  await settle();
  fireEvent.click(screen.getByRole('button', { name: 'SDR' }));
  await settle();
  return h;
}

const press = async (name: string | RegExp) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};

const type = (label: string, value: string) => {
  fireEvent.change(screen.getByLabelText(new RegExp(`^${label}`)), { target: { value } });
};

/** Confirms a change that affects the reception, when the station asks. */
async function confirmReception() {
  const confirm = screen.queryByRole('button', { name: 'Save the change' });
  if (confirm !== null) await press('Save the change');
  await settle();
}

/** Saves the open receiver dialog (ADR-035): the options that affect the reception ask first. */
async function saveDialog() {
  const dialog = screen.getAllByRole('dialog').find((candidate) => within(candidate).queryByRole('button', { name: 'Save' }) !== null);
  if (dialog === undefined) throw new Error('no dialog with a Save button');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await settle();
  await settle();
  await confirmReception();
}

/** The card of a receiver in the list. */
function cardOf(id: string): HTMLElement {
  const card = document.querySelector(`[data-device="${id}"]`);
  if (!(card instanceof HTMLElement)) throw new Error(`no card for ${id}`);
  return card;
}

/** The `remoteSources` value of the last save. */
function saved(h: ReturnType<typeof harness>): unknown {
  return (h.save.mock.calls.at(-1)?.[1] as { remoteSources: unknown } | undefined)?.remoteSources;
}

describe('the remote sources model', () => {
  it('holds one row per source and saves the same list the file has', () => {
    expect(editorOf(REMOTE)).toBe('remoteSources');
    const rows = toDraft(REMOTE, STORED);
    expect(rows).toHaveLength(1);
    expect(fromDraft(REMOTE, rows)).toEqual({ ok: true, value: STORED });
    expect(toDraft(REMOTE, undefined)).toEqual([]);
    expect(fromDraft(REMOTE, [])).toEqual({ ok: true, value: [] });
  });

  it('keeps an option this version does not know, and writes only the options of the protocol', () => {
    const rows = rowsFromJson([{ ...STORED[0], options: { 'rtltcp.biasTeeFork': true, 'rtltcp.future': 3 } }]);
    const [json] = rowsToJson(rows) as { options: Record<string, unknown> }[];
    expect(json?.options).toEqual({ 'rtltcp.biasTeeFork': true, 'rtltcp.future': 3 });
    const spy = rowsToJson([{ ...(rows[0] as (typeof rows)[number]), protocol: 'spyserver', format: 'cu8' }]) as {
      options: Record<string, unknown>;
    }[];
    expect(spy[0]?.options['spyserver.format']).toBe('cu8');
    expect(spy[0]?.options['rtltcp.biasTeeFork']).toBeUndefined();
  });

  it('reads times in seconds with a comma or a point, and ports as whole numbers', () => {
    expect(parseSeconds('0.5')).toBe(500);
    expect(parseSeconds('2,5')).toBe(2500);
    expect(parseSeconds('abc')).toBeNull();
    expect(parseSeconds('')).toBeNull();
    expect(parsePort('1234')).toBe(1234);
    expect(parsePort('0')).toBeNull();
    expect(parsePort('70000')).toBeNull();
    expect(parsePort('12a')).toBeNull();
  });

  it('refuses a row that is not complete, or an identifier used twice', () => {
    const base = { ...emptyRow([]), id: 'a', name: 'A', host: 'pi.lan' };
    expect(rowProblem(base, [base], 0)).toBeNull();
    expect(rowProblem({ ...base, id: 'Bad Id' }, [base], 0)).toBe('missingSourceId');
    expect(rowProblem({ ...base, name: ' ' }, [base], 0)).toBe('missingSourceName');
    expect(rowProblem({ ...base, host: '' }, [base], 0)).toBe('missingHost');
    expect(rowProblem({ ...base, port: '0' }, [base], 0)).toBe('badPort');
    expect(rowProblem({ ...base, maxIntervalS: 'x' }, [base], 0)).toBe('badSeconds');
    expect(rowProblem(base, [base, base], 0)).toBe('duplicateSourceId');
  });

  it('estimates the bandwidth as the ADR does, per protocol, decimation and format', () => {
    // rtl_tcp: 2 bytes per sample of the whole band.
    expect(estimateBitsPerSecond('rtltcp', 2_048_000, 1, 'cs16')).toBe(32_768_000);
    expect(estimateBitsPerSecond('rtltcp', 2_400_000, 1, 'cs16')).toBe(38_400_000);
    // SpyServer: the decimated band, 2 or 4 bytes a sample.
    expect(estimateBitsPerSecond('spyserver', 6_000_000, 4, 'cs16')).toBe(48_000_000);
    expect(estimateBitsPerSecond('spyserver', 2_400_000, 2, 'cu8')).toBe(19_200_000);
  });
});

describe('the remote receivers (task 295: one list, one dialog each)', () => {
  it('lists the stored sources with their protocol and address, edits one in a dialog and passes the axe check', async () => {
    await open({ stored: STORED });
    const card = cardOf('rtltcp:net:shed');
    expect(within(card).getByText('Shed receiver')).toBeInTheDocument();
    expect(within(card).getByText('pi.lan:1234')).toBeInTheDocument();
    expect(within(card).getByText('Remote · rtl_tcp')).toBeInTheDocument();
    fireEvent.click(within(card).getByRole('button', { name: 'Edit' }));
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'Settings of Shed receiver' });
    // The protocol's own option only; no editor opens inside the page.
    expect(within(dialog).getByRole('switch', { name: /RTL-SDR Blog fork/ })).toBeInTheDocument();
    expect(within(dialog).queryByLabelText(/^Format sent over the network/)).toBeNull();
    expect(screen.queryByRole('button', { name: 'Done' })).toBeNull();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('adds a source with the defaults of its protocol and saves it from its dialog', async () => {
    const h = await open();
    expect(screen.getByText('No remote source is configured.')).toBeInTheDocument();
    await press('Add a remote receiver');
    expect(screen.getByRole('dialog', { name: 'New remote receiver' })).toBeInTheDocument();
    type('Name', 'Roof Pi');
    type('Identifier', 'roof');
    type('Host', '192.168.1.20');
    await saveDialog();
    expect(saved(h)).toEqual([
      {
        id: 'roof',
        name: 'Roof Pi',
        protocol: 'rtltcp',
        host: '192.168.1.20',
        port: 1234,
        connectTimeoutMs: 5000,
        inactivityTimeoutMs: 5000,
        reconnect: { enabled: true, initialIntervalMs: 2000, maxIntervalMs: 60000 },
        options: { 'rtltcp.biasTeeFork': false },
      },
    ]);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('shows the options of a SpyServer only, with one format sent over the network, and moves the default port', async () => {
    const h = await open();
    await press('Add a remote receiver');
    fireEvent.change(screen.getByLabelText(/^Protocol/), { target: { value: 'spyserver' } });
    expect(screen.getByLabelText(/^Port/)).toHaveValue('5555');
    expect(screen.getAllByLabelText(/^Format sent over the network/)).toHaveLength(1);
    expect(screen.queryByRole('switch', { name: /RTL-SDR Blog fork/ })).toBeNull();
    fireEvent.change(screen.getByLabelText(/^Format sent over the network/), { target: { value: 'cu8' } });
    type('Name', 'Garden');
    type('Host', 'spy.example.org');
    await saveDialog();
    const [source] = saved(h) as { protocol: string; port: number; options: Record<string, unknown> }[];
    expect(source?.protocol).toBe('spyserver');
    expect(source?.port).toBe(5555);
    expect(source?.options).toEqual({ 'spyserver.format': 'cu8' });
  });

  it('refuses a source that is not complete, sends nothing on Cancel, and puts the problems of the server on their control', async () => {
    const problems = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'invalid',
      status: 400,
      errorClass: 'invalid_input',
      fields: [{ field: 'sdr.remoteSources.0.host', code: 'config.invalid_format', message: 'Host refused.' }],
    });
    const h = await open({ stored: STORED, saved: problems });
    await press('Add a remote receiver');
    await saveDialog();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getAllByText('Give this source a name.').length).toBeGreaterThan(0);
    await press('Cancel');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(h.save).not.toHaveBeenCalled();
    fireEvent.click(within(cardOf('rtltcp:net:shed')).getByRole('button', { name: 'Edit' }));
    await settle();
    await saveDialog();
    expect(h.save).toHaveBeenCalledTimes(1);
    // The dialog stays open with the problem on its control.
    expect(screen.getByLabelText(/^Host/)).toHaveAccessibleDescription(/does not have the required format/);
    expect(screen.getByLabelText(/^Host/)).toBeInvalid();
  });

  it('fixes the identifier of a saved source and removes a source after a confirmation, saved at once', async () => {
    const h = await open({ stored: STORED });
    fireEvent.click(within(cardOf('rtltcp:net:shed')).getByRole('button', { name: 'Edit' }));
    await settle();
    expect(screen.getByLabelText(/^Identifier/)).toHaveAttribute('readonly');
    await press('Cancel');
    fireEvent.click(within(cardOf('rtltcp:net:shed')).getByRole('button', { name: 'Remove' }));
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'Remove this receiver?' });
    expect(within(dialog).getByText(/are removed from the station/)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove' }));
    await settle();
    await confirmReception();
    expect(saved(h)).toEqual([]);
  });

  it('tests the saved source: what the server greets with, or why it cannot be reached', async () => {
    const answers: SdrRemoteTest[] = [
      {
        sourceId: 'shed',
        protocol: 'rtltcp',
        host: 'pi.lan',
        port: 1234,
        ok: true,
        elapsedMs: 42,
        server: { manufacturer: 'rtl_tcp', model: 'R820T (29 gains)', serial: null },
        reason: null,
      },
      {
        sourceId: 'shed',
        protocol: 'rtltcp',
        host: 'pi.lan',
        port: 1234,
        ok: false,
        elapsedMs: 3,
        server: null,
        reason: { code: 'sdr.connection_refused', message: 'refused' },
      },
    ];
    const h = await open({ stored: STORED, test: () => Promise.resolve(answers.shift() as SdrRemoteTest) });
    await press('Test the connection to Shed receiver');
    expect(h.test).toHaveBeenCalledWith('shed');
    expect(screen.getByText('The server answered in 42 ms')).toBeInTheDocument();
    expect(screen.getByText(/Receiver: rtl_tcp R820T \(29 gains\)/)).toBeInTheDocument();
    await press('Test the connection to Shed receiver');
    expect(screen.getByText('The server could not be reached')).toBeInTheDocument();
    expect(screen.getByText('The server refused the connection: nothing listens on that port.')).toBeInTheDocument();
  });

  it('says why a test was not made', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'device.already_connected',
      message: 'connected',
      status: 409,
      errorClass: 'conflict',
    });
    const h = await open({ stored: STORED, test: () => Promise.reject(refused) });
    await press('Test the connection to Shed receiver');
    expect(screen.getByText('The test was not made')).toBeInTheDocument();
    expect(h.test).toHaveBeenCalledTimes(1);
  });

  it('holds the connection and the receiver settings of a remote receiver in one dialog, with one sample format and the network use of the chosen rate', async () => {
    const SPY = [{ ...STORED[0], id: 'roof', name: 'Roof', protocol: 'spyserver', port: 5555, options: { 'spyserver.format': 'cu8' } }];
    const ID = 'spyserver:net:roof';
    const h = await open({
      stored: SPY,
      devices: {
        [ID]: {
          connectAtStartup: false,
          reconnect: { enabled: true, initialIntervalMs: 1000, maxIntervalMs: 30000 },
          settings: { frequencyHz: 1_694_100_000, sampleRate: 2_400_000, bandwidthHz: null, gain: { mode: 'overall', db: 0 }, agc: null, format: 'cu8', deviceSettings: {} },
          biasTee: false,
          recordAtStartup: false,
        },
      },
      capabilities: SPY_CAPS,
    });
    fireEvent.click(within(cardOf(ID)).getByRole('button', { name: 'Edit' }));
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'Settings of Roof' });
    expect(within(dialog).getByRole('group', { name: 'Connection' })).toBeInTheDocument();
    expect(within(dialog).getByRole('group', { name: 'Receiver settings' })).toBeInTheDocument();
    // One format control: the network one. The receiver's is a fact set by the connection.
    expect(within(dialog).getAllByRole('combobox', { name: /format/i })).toHaveLength(1);
    expect(within(dialog).getByText('cu8 (8 bits)')).toBeInTheDocument();
    expect(within(dialog).getByText(/Set by the connection of this remote receiver/)).toBeInTheDocument();
    // 2.4 MS/s as 8-bit: 2.4e6 × 2 bytes × 8 bits.
    expect(within(dialog).getByText(/^About /)).toHaveTextContent('About 38.4 Mbit/s');
    fireEvent.change(within(dialog).getByRole('combobox', { name: 'Sample rate' }), { target: { value: '1200000' } });
    expect(within(dialog).getByText(/^About /)).toHaveTextContent('About 19.2 Mbit/s');
    await saveDialog();
    const values = h.save.mock.calls.at(-1)?.[1] as { devices: Record<string, { settings: { sampleRate: number } }> };
    expect(values.devices[ID]?.settings.sampleRate).toBe(1_200_000);
  });
});

describe('the help and the recommendations of the receiver dialog (task 296)', () => {
  const SPY = [{ ...STORED[0], id: 'roof', name: 'Roof', protocol: 'spyserver', port: 5555, options: { 'spyserver.format': 'cs16' } }];
  const ID = 'spyserver:net:roof';
  const entry = (sampleRate: number) => ({
    connectAtStartup: false,
    reconnect: { enabled: true, initialIntervalMs: 1000, maxIntervalMs: 30000 },
    settings: { frequencyHz: 1_694_100_000, sampleRate, bandwidthHz: null, gain: { mode: 'overall', db: 0 }, agc: null, format: 'cu8', deviceSettings: {} },
    biasTee: false,
    recordAtStartup: false,
  });
  const CAPS: SdrCapabilities = { ...SPY_CAPS, sampleRates: { kind: 'list', values: [937_500, 1_875_000, 3_750_000] } };

  async function openDialog(options: Options) {
    const h = await open(options);
    fireEvent.click(within(cardOf(ID)).getByRole('button', { name: 'Edit' }));
    await settle();
    await settle();
    return { h, dialog: screen.getByRole('dialog', { name: 'Settings of Roof' }) };
  }

  it('says what the receptions of the receiver need, suggests the smallest rate that meets it and warns below it', async () => {
    const { h, dialog } = await openDialog({
      stored: SPY,
      devices: { [ID]: entry(937_500) },
      capabilities: CAPS,
      instances: { 'goes-19': { plugin: 'goes-hrit', source: { device: ID } } },
    });
    // GOES-R HRIT declares 1.854 MS/s: the smallest accepted rate at or above it is 1.875 MS/s.
    expect(within(dialog).getByText('Your receptions on this receiver (goes-19) need at least 1.854 MS/s.')).toBeInTheDocument();
    expect(within(dialog).getByText(/^Suggested: 1.875 MS\/s/)).toBeInTheDocument();
    expect(within(dialog).getByRole('option', { name: '1,875,000 S/s (suggested)' })).toBeInTheDocument();
    expect(within(dialog).getByText(/below the 1.854 MS\/s your receptions need/)).toBeInTheDocument();
    // Every receiver field says what it is.
    expect(within(dialog).getByRole('combobox', { name: 'Sample rate' })).toHaveAccessibleDescription(/how wide a slice of the spectrum/);
    expect(within(dialog).getByText(/Start low and raise it until the signal quality stops improving/)).toBeInTheDocument();
    expect(within(dialog).getByText(/sends power through the antenna cable/)).toBeInTheDocument();
    // The network format gives the use of each format at the chosen rate, and the advice.
    expect(within(dialog).getByLabelText(/^Format sent over the network/)).toHaveAccessibleDescription(/8-bit about 15 Mbit\/s, 16-bit about 30 Mbit\/s/);
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset['theme'] = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset['theme'];
    fireEvent.click(within(dialog).getByRole('button', { name: 'Use the suggested value' }));
    await settle();
    expect(within(dialog).getByRole('combobox', { name: 'Sample rate' })).toHaveValue('1875000');
    expect(within(dialog).queryByText(/below the 1.854 MS\/s/)).toBeNull();
    expect(within(dialog).queryByRole('button', { name: 'Use the suggested value' })).toBeNull();
    await saveDialog();
    const values = h.save.mock.calls.at(-1)?.[1] as { devices: Record<string, { settings: { sampleRate: number } }> };
    expect(values.devices[ID]?.settings.sampleRate).toBe(1_875_000);
  });

  it('says so when no reception uses the receiver, and invents no recommendation', async () => {
    const { dialog } = await openDialog({ stored: SPY, devices: { [ID]: entry(937_500) }, capabilities: CAPS, instances: {} });
    expect(within(dialog).getByText(/No reception uses this receiver yet/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/^Suggested:/)).toBeNull();
    expect(within(dialog).queryByRole('option', { name: /suggested/ })).toBeNull();
  });

  it('warns when the receiver accepts no rate the receptions need', async () => {
    const { dialog } = await openDialog({
      stored: SPY,
      devices: { [ID]: entry(937_500) },
      capabilities: { ...CAPS, sampleRates: { kind: 'list', values: [937_500] } },
      instances: { 'goes-19': { plugin: 'goes-hrit', source: { device: ID } } },
    });
    expect(within(dialog).getByText(/This receiver accepts no sample rate of at least 1.854 MS\/s/)).toBeInTheDocument();
  });
});
