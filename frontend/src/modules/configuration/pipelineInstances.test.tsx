// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import pluginSample from '../../../../tests/data/api/plugin-detail.json';
import { ApiClientError } from '../../api/errors';
import { isConfigSchema, isPluginDetail } from '../../api/guards';
import type {
  ConfigDocument,
  ConfigField,
  ConfigSchema,
  PipelineList,
  PluginDetail,
  PluginMetadata,
  PluginParameter,
  PluginPipeline,
  PluginSummary,
  SatelliteList,
  SdrDeviceList,
} from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { INTERFACE_MODE_KEY } from '../../shared/interfaceMode';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';
import { editorOf, fromDraft, toDraft } from './fieldModel';
import {
  duplicateRow,
  effectiveValue,
  emptyRow,
  rowProblem,
  rowsFromJson,
  rowsToJson,
  withParameterDraft,
  withParameterReset,
  withPlugin,
  type InstanceRow,
} from './pipelineInstances';

beforeEach(() => {
  window.localStorage.clear();
  // These tests exercise the advanced editors; the simple setup has its own tests.
  window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
});

if (!isConfigSchema(schemaSample) || !isPluginDetail(pluginSample)) throw new Error('unexpected sample');
/** The metadata the backend serves (`tests/data/api/config-schema.json`, checked by its contract test). */
const INSTANCES = schemaSample.fields.find((field) => field.key === 'pipelines.instances') as ConfigField;

const DEVICE_ID = 'airspy:sn:A74068C82F6B6D5F';

const param = (partial: Partial<PluginParameter> & Pick<PluginParameter, 'key' | 'kind' | 'default'>): PluginParameter => ({
  unit: null,
  descriptionKey: `stage.test.${partial.key}`,
  live: false,
  ...partial,
});

/** A GOES HRIT-like pipeline: a demodulator with parameters of every kind, and a stage with none. */
const GOES_PIPELINE: PluginPipeline = {
  id: 'goes-hrit-reception',
  name: 'GOES HRIT reception',
  version: '1.0.0',
  contractVersion: 1,
  links: [],
  stages: [
    {
      id: 'demod',
      kind: 'goes.demod',
      inputs: [],
      outputs: [],
      parameters: [
        param({ key: 'symbol_rate', unit: 'Bd', kind: { type: 'float', min: 1000, max: 2_000_000 }, default: 927_000 }),
        param({ key: 'agc', kind: { type: 'boolean' }, default: true, live: true }),
        param({ key: 'mode', kind: { type: 'enumeration', choices: ['fast', 'slow'] }, default: 'fast' }),
      ],
    },
    { id: 'decode', kind: 'goes.decode', inputs: [], outputs: [], parameters: [] },
  ],
};

/** A pipeline of a kind the application has no stage factory for: its parameters are not known. */
const OTHER_PIPELINE: PluginPipeline = {
  id: 'other-chain',
  name: 'Other chain',
  version: '1.0.0',
  contractVersion: 1,
  links: [],
  stages: [{ id: 'mystery', kind: 'other.mystery', inputs: [], outputs: [], parameters: null }],
};

function summary(position: number, id: string, name: string, state: PluginSummary['state'] = 'available'): PluginSummary {
  return { position, id, name, protocol: id, version: '0.1.0', state, reasons: [] };
}

function detail(id: string, name: string, pipeline: PluginPipeline, satellites: string[]): PluginDetail {
  const metadata: PluginMetadata = {
    id,
    name,
    version: '0.1.0',
    description: 'A test plugin.',
    protocol: id,
    supportedSatellites: satellites,
    capabilities: [],
    hardwareRequirements: { minSampleRate: 1, minBandwidthHz: 1, platforms: [] },
    configurationParameters: [],
    availablePipelines: [pipeline],
    outputFormats: [],
    dependencies: [],
    compatibility: { pluginContract: '1.0', pipelineContract: 1, stageContract: '1.0', validatedPlatforms: [] },
  };
  return { ...summary(0, id, name), metadata };
}

const PLUGINS = [summary(0, 'goes-hrit', 'GOES HRIT'), summary(1, 'other', 'Other plugin'), summary(2, 'broken', 'Broken plugin', 'error')];
const DETAILS: Record<string, PluginDetail> = {
  'goes-hrit': detail('goes-hrit', 'GOES HRIT', GOES_PIPELINE, ['goes-16', 'goes-18']),
  other: detail('other', 'Other plugin', OTHER_PIPELINE, ['noaa-19']),
};

const profile = (id: string, name: string) => ({ profile: { id, name }, effectiveTransmissions: [], suggested: false, selectedBy: [] });
const SATELLITES = {
  revision: '1',
  profiles: [profile('goes-16', 'GOES-16'), profile('goes-18', 'GOES-18'), profile('noaa-19', 'NOAA 19')],
  skipped: [],
  ignoredOverrides: [],
  selections: [],
  suggestion: null,
} as unknown as SatelliteList;

const device = (id: string, model: string, configured: boolean, state: string) => ({
  id,
  driver: id.split(':')[0],
  model,
  configured,
  detected: true,
  availability: { state, lifecycle: null, standardState: null, reason: null, owner: null },
});
const DEVICES = {
  revision: 1,
  lastScan: null,
  scanIntervalSeconds: 5,
  devices: [device(DEVICE_ID, 'Airspy Mini', true, 'free'), device('rtlsdr:sn:00000001', 'RTL-SDR', false, 'free')],
  drivers: [],
} as unknown as SdrDeviceList;

const SINCE = '2026-11-14T10:00:00.000Z';
const running = (name: string, state: string): PipelineList['instances'][number] =>
  ({
    name,
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: DEVICE_ID,
    satellite: null,
    autostart: false,
    state: { name: state, reason: null, since: SINCE },
    lastError: null,
  }) as PipelineList['instances'][number];

const STORED = {
  main: {
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: { device: DEVICE_ID },
    satellite: 'goes-18',
    parameters: { demod: { symbol_rate: 1_000_000.0 } },
    autostart: true,
  },
  replay: {
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: { file: 'goes.raw' },
    satellite: null,
    parameters: {},
    autostart: false,
  },
};

interface Options {
  readonly stored?: Record<string, unknown>;
  readonly instances?: PipelineList['instances'];
  readonly saved?: Error;
  readonly plugins?: () => Promise<{ contract: string; plugins: PluginSummary[] }>;
  readonly newReception?: boolean;
  readonly devices?: SdrDeviceList;
}

function harness(options: Options = {}) {
  const schema: ConfigSchema = { ...schemaSample, sections: ['pipelines'], fields: [INSTANCES] };
  const document: ConfigDocument = {
    revision: '00ab-1',
    restartPending: [],
    settings: {
      pipelines: { instances: options.stored ?? {} },
      sdr: { playbackFiles: { 'goes.raw': { path: 'playback/goes.raw', format: 'cs16', sampleRate: 2_400_000, frequencyHz: 1_694_100_000 } } },
    },
  };
  const save = vi.fn<ConfigurationApi['saveConfigSection']>(() =>
    options.saved !== undefined
      ? Promise.reject(options.saved)
      : Promise.resolve({ revision: '00ab-2', changedSections: [], restartPending: [], warnings: [] }),
  );
  const unused = () => Promise.reject(new Error('unused'));
  const getPlugin = vi.fn<ConfigurationApi['getPlugin']>((id) => {
    const found = DETAILS[id];
    return found === undefined ? Promise.reject(new Error('unknown plugin')) : Promise.resolve(found);
  });
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(document),
    getConfigSchema: () => Promise.resolve(schema),
    getRestartCapability: () => Promise.resolve({ available: false }),
    validateConfigSection: () => Promise.resolve({ valid: true, issues: [] }),
    saveConfigSection: save,
    requestRestart: () => Promise.resolve({ restarting: true }),
    getPlatform: unused,
    getSatellites: () => Promise.resolve(SATELLITES),
    getSdrDevices: () => Promise.resolve(options.devices ?? DEVICES),
    rescanSdrDevices: unused,
    getSdrCapabilities: unused,
    probeSdrDevice: unused,
    testRemoteSource: () => Promise.reject(new Error('the remote sources are not tested by this test')),
    getPlugins: options.plugins ?? (() => Promise.resolve({ contract: '1.0', plugins: PLUGINS })),
    getPlugin,
    getPipelines: () => Promise.resolve({ instances: options.instances ?? [] }),
    commandPipeline: () => Promise.reject(new Error('the pipelines are not commanded by this test')),
  };
  return { api, save, getPlugin };
}

const settle = () =>
  act(async () => {
    for (let step = 0; step < 8; step += 1) await Promise.resolve();
  });

async function open(options: Options = {}) {
  const h = harness(options);
  const socket = { subscribe: (() => () => undefined) as never };
  render(
    <TestProviders>
      <ConfigurationPage api={h.api} socket={socket} initialSection="pipelines" newReception={options.newReception ?? false} />
    </TestProviders>,
  );
  await settle();
  return h;
}

const press = async (name: string | RegExp) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};

/** Types into a control found by the start of its label (a required label ends with a mark). */
const type = (label: string, value: string) => {
  fireEvent.change(screen.getByLabelText(new RegExp(`^${label}`)), { target: { value } });
};

const choose = async (label: string, value: string) => {
  type(label, value);
  await settle();
};

/** Saves; the instances affect the reception, so the change is confirmed. */
/** Confirms a change that affects the reception, when the station asks. */
async function confirmReception() {
  const confirm = screen.queryByRole('button', { name: 'Save the change' });
  if (confirm !== null) fireEvent.click(confirm);
  await settle();
  await settle();
}

/** Saves the open reception dialog (ADR-035: each reception is saved from its own dialog). */
async function save() {
  const dialog = screen.getAllByRole('dialog').find((candidate) => within(candidate).queryByRole('button', { name: 'Save' }) !== null);
  if (dialog === undefined) throw new Error('no dialog with a Save button');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await settle();
  await settle();
  await confirmReception();
}

/** The `instances` value of the last save. */
function saved(h: ReturnType<typeof harness>): unknown {
  return (h.save.mock.calls.at(-1)?.[1] as { instances: unknown } | undefined)?.instances;
}

describe('the pipeline instances model', () => {
  it('has the typed editor for the field the server describes', () => {
    expect(editorOf(INSTANCES)).toBe('pipelineInstances');
    expect(INSTANCES.maxItems).toBe(32);
  });

  it('holds one row per instance and saves the object it read', () => {
    const rows = toDraft(INSTANCES, STORED);
    expect(rows).toHaveLength(2);
    expect(fromDraft(INSTANCES, rows)).toEqual({ ok: true, value: STORED });
    expect(toDraft(INSTANCES, undefined)).toEqual([]);
    expect(fromDraft(INSTANCES, [])).toEqual({ ok: true, value: {} });
  });

  it('keeps a stored value the plugin does not describe, instead of dropping it', () => {
    const stored = { a: { plugin: 'p', pipeline: 'q', source: { file: 'f' }, satellite: null, parameters: { old: { gone: 3 } }, autostart: false } };
    expect(fromDraft(INSTANCES, toDraft(INSTANCES, stored))).toEqual({ ok: true, value: stored });
  });

  it('refuses a row that is not complete, or a name used twice', () => {
    const row = { ...emptyRow(), name: 'a', plugin: 'p', pipeline: 'q', source: { kind: 'file', id: 'f' } as const };
    expect(rowProblem(row, [row], 0)).toBeNull();
    expect(rowProblem({ ...row, name: ' ' }, [row], 0)).toBe('missingName');
    expect(rowProblem(row, [row, row], 0)).toBe('duplicateName');
    expect(rowProblem({ ...row, plugin: '' }, [row], 0)).toBe('missingPlugin');
    expect(rowProblem({ ...row, pipeline: '' }, [row], 0)).toBe('missingPipeline');
    expect(rowProblem({ ...row, source: null }, [row], 0)).toBe('missingSource');
    expect(rowProblem({ ...row, invalid: ['demod\u0000x'] }, [row], 0)).toBe('badParameter');
    expect(fromDraft(INSTANCES, [{ ...row, plugin: '' }])).toEqual({ ok: false, problems: [{ row: 0, reason: 'missingPlugin' }] });
  });

  it('stores a parameter only when it differs from the default, and restores it', () => {
    const parameter = (GOES_PIPELINE.stages[0]?.parameters as PluginParameter[])[0] as PluginParameter;
    let row: InstanceRow = { ...emptyRow(), name: 'a', plugin: 'p', pipeline: 'q', source: { kind: 'file', id: 'f' } };
    row = withParameterDraft(row, 'demod', parameter, '1000000');
    expect(row.parameters).toEqual({ demod: { symbol_rate: 1_000_000 } });
    expect(effectiveValue(row, 'demod', parameter)).toBe(1_000_000);
    row = withParameterDraft(row, 'demod', parameter, '927000');
    expect(row.parameters['demod']).toEqual({});
    row = withParameterDraft(row, 'demod', parameter, 'fast');
    expect(row.invalid).toHaveLength(1);
    expect(rowsToJson([row])).toMatchObject({ a: { parameters: {} } });
    row = withParameterReset(row, 'demod', 'symbol_rate');
    expect(row.invalid).toEqual([]);
  });

  it('keeps the pass gate of an instance, with the default margin for one not given', () => {
    const gated = {
      plugin: 'meteor-lrpt',
      pipeline: 'meteor-lrpt-reception',
      source: { device: DEVICE_ID },
      satellite: 'meteor-m2-4',
      parameters: {},
      autostart: false,
      passGate: { startMarginSeconds: 120, stopMarginSeconds: 30 },
    };
    expect(fromDraft(INSTANCES, toDraft(INSTANCES, { gated }))).toEqual({ ok: true, value: { gated } });
    const [defaults] = rowsFromJson({ gated: { ...gated, passGate: { stopMarginSeconds: 10 } } }) as [InstanceRow];
    expect(defaults.passGate).toEqual({ startMarginSeconds: 60, stopMarginSeconds: 10, recordIq: false });
    // The recording switch is stored only when it is on, and read back.
    const recording = { ...gated, passGate: { startMarginSeconds: 120, stopMarginSeconds: 30, recordIq: true } };
    expect(fromDraft(INSTANCES, toDraft(INSTANCES, { recording }))).toEqual({ ok: true, value: { recording } });
    expect((rowsFromJson({ recording }) as [InstanceRow])[0].passGate?.recordIq).toBe(true);
    const [plain] = rowsFromJson(STORED) as [InstanceRow];
    expect(plain.passGate).toBeNull();
    expect(rowsToJson([plain])['main']).not.toHaveProperty('passGate');
    // A copy shares the source: it is not gated either.
    expect(duplicateRow(defaults, [defaults], 64).passGate).toBeNull();
  });

  it('names a copy freely and keeps it from starting by itself', () => {
    const [main, replay] = rowsFromJson(STORED) as [ReturnType<typeof emptyRow>, ReturnType<typeof emptyRow>];
    const copy = duplicateRow(main, [main, replay], 64);
    expect(copy.name).toBe('main-copy');
    expect(copy.autostart).toBe(false);
    expect(copy.parameters).toEqual(main.parameters);
    expect(duplicateRow(main, [main, replay, copy], 64).name).toBe('main-copy-2');
    expect(duplicateRow({ ...main, name: 'x'.repeat(64) }, [], 64).name).toHaveLength(64);
  });

  it('clears what no longer applies when the plugin changes', () => {
    const [main] = rowsFromJson(STORED) as [ReturnType<typeof emptyRow>];
    const changed = withPlugin(main, 'other');
    expect(changed).toMatchObject({ plugin: 'other', pipeline: '', satellite: '', parameters: {}, invalid: [] });
    expect(withPlugin(main, 'goes-hrit')).toBe(main);
  });
});

describe('the pipeline instances editor', () => {
  it('lists the declared instances with their source, satellite and state', async () => {
    await open({ stored: STORED, instances: [running('main', 'Running')] });
    const table = screen.getByRole('table', { name: 'Declared pipeline instances' });
    const rows = within(table).getAllByRole('row');
    expect(rows).toHaveLength(3);
    const first = within(rows[1] as HTMLElement);
    expect(first.getByText('main')).toBeInTheDocument();
    expect(first.getByText('goes-hrit / goes-hrit-reception')).toBeInTheDocument();
    expect(first.getByText(DEVICE_ID)).toBeInTheDocument();
    expect(first.getByText('goes-18')).toBeInTheDocument();
    expect(first.getByText('Running')).toBeInTheDocument();
    // An instance not read by the station yet says so; nothing is shown as running.
    expect(within(rows[2] as HTMLElement).getByText('Not applied yet')).toBeInTheDocument();
    expect(within(rows[2] as HTMLElement).getByText('goes.raw (file)')).toBeInTheDocument();
  });

  it('marks a running reception whose saved configuration waits for a restart (task 232)', async () => {
    await open({
      stored: STORED,
      instances: [{ ...running('main', 'Running'), restartNeeded: true }, { ...running('replay', 'Stopped'), restartNeeded: false }],
    });
    const rows = within(screen.getByRole('table', { name: 'Declared pipeline instances' })).getAllByRole('row');
    expect(within(rows[1] as HTMLElement).getByText('Restart needed')).toBeInTheDocument();
    expect(within(rows[2] as HTMLElement).queryByText('Restart needed')).toBeNull();
  });

  it('says that a saved reception applies at once, not after a restart of the station (task 232)', async () => {
    await open();
    await press('Add a reception');
    expect(screen.getByText(/A saved reception applies at once, without restarting the station/)).toBeInTheDocument();
    expect(screen.queryByText(/after the next restart/)).toBeNull();
    expect(screen.queryByText(/read when the station starts/i)).toBeNull();
  });

  it('says so when no reception is declared, and offers no text input for code', async () => {
    await open();
    expect(screen.getByText('No reception is declared.')).toBeInTheDocument();
    expect(document.querySelector('textarea')).toBeNull();
  });

  it('offers a remote source with its protocol, its address and its state, whether or not it has an entry of its own', async () => {
    const remote = {
      ...device('rtltcp:net:shed', '', false, 'owned'),
      driver: 'rtltcp',
      availability: { state: 'owned', lifecycle: 'reconnecting', standardState: 'Warning', reason: null, owner: null },
      remote: {
        sourceId: 'shed',
        name: 'Shed receiver',
        protocol: 'rtltcp',
        host: 'pi.lan',
        port: 1234,
        driverState: 'Available',
        driverReason: null,
        unreachable: null,
        server: null,
        attempt: 1,
        nextAttemptInMs: 2000,
      },
    };
    const devices = { ...DEVICES, devices: [...DEVICES.devices, remote] } as unknown as SdrDeviceList;
    await open({ devices });
    await press('Add a reception');
    await choose('Plugin', 'goes-hrit');
    await choose('Pipeline', 'goes-hrit-reception');
    const sources = within(screen.getByLabelText(/^Source/)).getAllByRole('option').map((o) => o.textContent);
    expect(sources).toContain('Shed receiver · remote rtl_tcp pi.lan:1234 · reconnecting');
    await choose('Source', 'device:rtltcp:net:shed');
    expect(screen.getByLabelText(/^Source/)).toHaveValue('device:rtltcp:net:shed');
  });

  it('creates a GOES HRIT reception from lists, without typing JSON, and saves the expected shape', async () => {
    const h = await open();
    await press('Add a reception');
    type('Name', 'goes-live');
    await choose('Plugin', 'goes-hrit');
    // Only what the plugin offers is listed.
    expect(within(screen.getByLabelText(/^Pipeline/)).getAllByRole('option').map((o) => o.textContent)).toEqual([
      'Choose a pipeline',
      'GOES HRIT reception',
    ]);
    await choose('Pipeline', 'goes-hrit-reception');
    // Receivers that are configured, then the declared playback files; an unconfigured receiver is not offered.
    const sources = within(screen.getByLabelText(/^Source/)).getAllByRole('option').map((o) => o.textContent);
    expect(sources).toEqual(['Choose a source', `Airspy Mini · ${DEVICE_ID} · free`, 'goes.raw']);
    await choose('Source', `device:${DEVICE_ID}`);
    // Only the satellites the plugin supports.
    expect(within(screen.getByLabelText(/^Satellite/)).getAllByRole('option').map((o) => o.textContent)).toEqual([
      'none',
      'GOES-16',
      'GOES-18',
    ]);
    await choose('Satellite', 'goes-18');
    fireEvent.click(screen.getByRole('switch', { name: /Start with the application/ }));
    // The parameters come from the descriptors of the plugin.
    type('symbol_rate', '1000000');
    fireEvent.change(screen.getByLabelText(/^mode/), { target: { value: 'slow' } });
    await save();
    expect(h.save).toHaveBeenCalledTimes(1);
    expect(saved(h)).toEqual({
      'goes-live': {
        plugin: 'goes-hrit',
        pipeline: 'goes-hrit-reception',
        source: { device: DEVICE_ID },
        satellite: 'goes-18',
        parameters: { demod: { symbol_rate: 1_000_000, mode: 'slow' } },
        autostart: true,
      },
    });
  });

  it('records the IQ of each pass only from a receiver, and saves the switch with the gate', async () => {
    const h = await open();
    await press('Add a reception');
    type('Name', 'pass');
    await choose('Plugin', 'goes-hrit');
    await choose('Pipeline', 'goes-hrit-reception');
    await choose('Source', 'file:goes.raw');
    await choose('Satellite', 'goes-18');
    fireEvent.click(screen.getByRole('switch', { name: /Start and stop with the passes/ }));
    // A playback file has no receiver to record: the switch is there and cannot be turned on.
    expect(screen.getByRole('switch', { name: /Record the IQ of each pass/ })).toBeDisabled();
    await choose('Source', `device:${DEVICE_ID}`);
    const record = screen.getByRole('switch', { name: /Record the IQ of each pass/ });
    expect(record).toBeEnabled();
    expect(record).not.toBeChecked();
    fireEvent.click(record);
    await save();
    expect(saved(h)).toMatchObject({
      pass: { source: { device: DEVICE_ID }, passGate: { startMarginSeconds: 60, stopMarginSeconds: 60, recordIq: true } },
    });
  });

  it('creates a reception fed by a playback file', async () => {
    const h = await open();
    await press('Add a reception');
    type('Name', 'replay');
    await choose('Plugin', 'goes-hrit');
    await choose('Pipeline', 'goes-hrit-reception');
    await choose('Source', 'file:goes.raw');
    await save();
    expect(saved(h)).toEqual({
      replay: { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { file: 'goes.raw' }, satellite: null, parameters: {}, autostart: false },
    });
  });

  it('resets the dependent choices when the plugin changes', async () => {
    const h = await open({ stored: STORED });
    await press('Edit the reception main');
    expect(screen.getByLabelText(/^Satellite/)).toHaveValue('goes-18');
    expect(screen.getByLabelText(/^symbol_rate/)).toHaveValue(1_000_000);
    await choose('Plugin', 'other');
    expect(screen.getByLabelText(/^Pipeline/)).toHaveValue('');
    expect(screen.getByLabelText(/^Satellite/)).toHaveValue('');
    // The satellites of the other plugin are the ones listed now.
    expect(within(screen.getByLabelText(/^Satellite/)).getAllByRole('option').map((o) => o.textContent)).toEqual(['none', 'NOAA 19']);
    expect(screen.queryByLabelText(/^symbol_rate/)).toBeNull();
    // Saving needs the pipeline again.
    await save();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getAllByText('Choose the pipeline of this reception.').length).toBeGreaterThan(0);
  });

  it('shows a name the server refuses on the Name control', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'invalid',
      status: 400,
      errorClass: 'invalid_input',
      fields: [{ field: 'pipelines.instances.TestStation', code: 'config.invalid_format', message: 'Name refused.' }],
    });
    await open({ saved: refused });
    await press('Add a reception');
    type('Name', 'TestStation');
    await choose('Plugin', 'goes-hrit');
    await choose('Pipeline', 'goes-hrit-reception');
    await choose('Source', `device:${DEVICE_ID}`);
    await save();
    // The dialog stays open with the problem on its control.
    const name = screen.getByLabelText(/^Name/);
    expect(name).toBeInvalid();
    expect(name).toHaveAccessibleDescription(/does not have the required format/);
  });

  it('offers a plugin that cannot run, marked and not selectable', async () => {
    await open();
    await press('Add a reception');
    const broken = within(screen.getByLabelText(/^Plugin/)).getByRole('option', { name: 'Broken plugin (error)' });
    expect(broken).toBeDisabled();
  });

  it('checks each parameter against its descriptor and refuses to save a bad one', async () => {
    const h = await open({ stored: STORED });
    await press('Edit the reception main');
    type('symbol_rate', '5');
    expect(screen.getByText('Enter a value from 1,000 to 2,000,000.')).toBeInTheDocument();
    expect(screen.getByLabelText(/^symbol_rate/)).toBeInvalid();
    await save();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getAllByText('Correct the marked parameters.').length).toBeGreaterThan(0);
    type('symbol_rate', '');
    expect(screen.getByText('Enter a number.')).toBeInTheDocument();
    type('symbol_rate', '927000');
    expect(screen.queryByText('Enter a number.')).toBeNull();
  });

  it('restores a parameter to its default', async () => {
    const h = await open({ stored: STORED });
    await press('Edit the reception main');
    await press('Reset symbol_rate to its default');
    expect(screen.getByLabelText(/^symbol_rate/)).toHaveValue(927_000);
    expect(screen.queryByRole('button', { name: 'Reset symbol_rate to its default' })).toBeNull();
    await save();
    expect((saved(h) as typeof STORED).main.parameters).toEqual({});
  });

  it('says when the parameters of a stage are not known, and changes none', async () => {
    const h = await open({ stored: { x: { plugin: 'other', pipeline: 'other-chain', source: { file: 'goes.raw' }, satellite: null, parameters: { mystery: { k: 1 } }, autostart: false } } });
    await press('Edit the reception x');
    expect(screen.getByText('Parameters of stage mystery are not known')).toBeInTheDocument();
    await save();
    // What the file had stays as it was.
    expect((saved(h) as Record<string, { parameters: unknown }>)['x']?.parameters).toEqual({ mystery: { k: 1 } });
  });

  it('refuses to remove a running reception and says why', async () => {
    await open({ stored: STORED, instances: [running('main', 'Running'), running('replay', 'Stopped')] });
    await press('Remove the reception main');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByText(/The reception main is running or starting/)).toBeInTheDocument();
    expect(screen.getByText('main')).toBeInTheDocument();
  });

  it('asks before removing a stopped reception', async () => {
    const h = await open({ stored: STORED, instances: [running('main', 'Running'), running('replay', 'Stopped')] });
    await press('Remove the reception replay');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(/The reception replay is no longer declared/)).toBeInTheDocument();
    expect(within(dialog).getByText(/disappears from the Pipeline Manager/)).toBeInTheDocument();
    await press('Cancel');
    expect(screen.getByText('replay')).toBeInTheDocument();
    await press('Remove the reception replay');
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    await settle();
    await confirmReception();
    // Removed and saved at once, without the page's Save.
    expect(saved(h)).toEqual({ main: STORED.main });
  });

  it('duplicates a reception under a new name, not starting by itself', async () => {
    const h = await open({ stored: STORED });
    await press('Duplicate the reception main');
    expect(screen.getByLabelText(/^Name/)).toHaveValue('main-copy');
    expect(screen.getByRole('switch', { name: /Start with the application/ })).not.toBeChecked();
    await save();
    expect(saved(h)).toEqual({ ...STORED, 'main-copy': { ...STORED.main, autostart: false } });
  });

  it('opens the form of a new reception on arrival when asked to', async () => {
    await open({ newReception: true });
    expect(screen.getByRole('heading', { name: 'New reception' })).toBeInTheDocument();
    expect(screen.getByLabelText(/^Plugin/)).toHaveValue('');
  });

  it('puts each problem of the server on the control that caused it', async () => {
    const problems = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'invalid',
      status: 400,
      errorClass: 'invalid_input',
      fields: [
        { field: 'pipelines.instances.main.source.device', code: 'config.invalid_format', message: 'Device refused.' },
        { field: 'pipelines.instances.main.plugin', code: 'config.invalid_format', message: 'Plugin refused.' },
      ],
    });
    await open({ stored: STORED, saved: problems });
    await press('Edit the reception main');
    await save();
    // The dialog stays open with the problems on their controls.
    expect(screen.getByLabelText(/^Source/)).toBeInvalid();
    expect(screen.getByLabelText(/^Plugin/)).toBeInvalid();
    expect(screen.getByLabelText(/^Pipeline/)).not.toBeInvalid();
  });

  it('shows the error state, never an empty list that looks valid, when a list cannot be read', async () => {
    await open({ plugins: () => Promise.reject(new Error('no plugins')) });
    expect(screen.queryByRole('button', { name: 'Add a reception' })).toBeNull();
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
  });

  it('has no accessibility violations, with the form open, in both themes', async () => {
    await open({ stored: STORED, instances: [running('main', 'Running')] });
    await press('Edit the reception main');
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset['theme'] = theme;
      expect(await accessibilityViolations(document.body)).toEqual([]);
    }
    delete document.documentElement.dataset['theme'];
  });
});
