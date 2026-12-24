// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import platformSample from '../../../../tests/data/api/system-platform.json';
import satellitesSample from '../../../../tests/data/api/satellites-list.json';
import { ApiClientError } from '../../api/errors';
import { isConfigDocument, isConfigSaved, isConfigSchema, isConfigValidation, isPlatformReport, isSatelliteList } from '../../api/guards';
import type {
  ConfigDocument,
  ConfigField,
  ConfigItem,
  ConfigSaved,
  ConfigSchema,
  ConfigValidation,
  PlatformReport,
  SatelliteList,
} from '../../api/types';
import type { RetentionApi } from '../../api/retention';
import { PermissionsProvider } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { INTERFACE_MODE_KEY } from '../../shared/interfaceMode';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';
import { editorOf, fromDraft, sameValue, toDraft } from './fieldModel';
import { issueMessage } from './issueMessage';

// The language chosen in one test is kept in the browser: start every test without one.
beforeEach(() => {
  window.localStorage.clear();
  // These tests exercise the advanced editors; the simple setup has its own tests.
  window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
});

const SECTIONS = ['general', 'network', 'interface', 'security', 'sdr', 'satellites', 'antenna', 'pipelines', 'processing', 'storage', 'database', 'images', 'monitoring', 'alerts', 'plugins'];

function field(key: string, kind: ConfigField['kind'], extra: Partial<ConfigField> = {}): ConfigField {
  return {
    key,
    kind,
    default: null,
    minimum: null,
    maximum: null,
    maxLength: null,
    maxItems: null,
    unit: null,
    restartRequired: true,
    affectsReception: false,
    environment: null,
    descriptionKey: `config.${key}`,
    secret: false,
    ...extra,
  };
}

function item(kind: ConfigItem['kind'], extra: Partial<ConfigItem> = {}): ConfigItem {
  return { kind, choices: null, minimum: null, maximum: null, maxLength: null, unit: null, ...extra };
}

if (!isPlatformReport(platformSample) || !isSatelliteList(satellitesSample)) throw new Error('unexpected sample');
const PLATFORM: PlatformReport = platformSample;
const SATELLITES: SatelliteList = satellitesSample;

const FIELDS: ConfigField[] = [
  field('general.dataDir', { type: 'path' }, { default: 'data' }),
  field('general.logLevel', { type: 'enumeration', values: ['error', 'warning', 'information', 'debug', 'trace'] }, { default: 'information' }),
  field('alerts.rules', { type: 'alertRules' }, { default: {}, restartRequired: false }),
  field('interface.language', { type: 'enumeration', values: ['en', 'pt-BR'] }, { default: 'en', restartRequired: false }),
  field('network.listenAddress', { type: 'ipAddress' }, { default: '127.0.0.1' }),
  field('network.port', { type: 'integer' }, { default: 8790, minimum: 1, maximum: 65535 }),
  field('network.allowedHosts', { type: 'hostNameList' }, {
    default: [],
    maxItems: 64,
    items: { key: null, value: item('hostName') },
  }),
  field('storage.productsDir', { type: 'path' }, { default: 'products', restartRequired: false }),
  field('storage.keepOtherFiles', { type: 'boolean' }, { default: true, restartRequired: false }),
  field('database.backend', { type: 'enumeration', values: ['sqlite', 'postgresql', 'mariadb'] }, { default: 'sqlite' }),
  field('database.host', { type: 'text' }, { default: '', maxLength: 253 }),
  field('processing.profileOverrides', { type: 'profileOverrides' }, {
    default: {},
    affectsReception: true,
    items: {
      key: item('text', { choices: 'profileParameters' }),
      value: item('parameterValue', { choices: 'profileParameters' }),
    },
  }),
];

const SCHEMA: ConfigSchema = { schemaVersion: 2, sections: SECTIONS, fields: FIELDS };

function document(language = 'en'): ConfigDocument {
  return {
    revision: '00ab-1',
    restartPending: [],
    settings: {
      general: { dataDir: 'data', logLevel: 'information' },
      interface: { language },
      network: { listenAddress: '127.0.0.1', port: 8790, allowedHosts: ['station.local', 'sat.example.org'] },
      processing: { profileOverrides: { fftMaxSize: 4096 } },
      storage: { productsDir: 'products', keepOtherFiles: false },
      database: { backend: 'sqlite', host: '' },
    },
  };
}

interface Harness {
  readonly api: ConfigurationApi;
  readonly save: ReturnType<typeof vi.fn<ConfigurationApi['saveConfigSection']>>;
  readonly validate: ReturnType<typeof vi.fn<ConfigurationApi['validateConfigSection']>>;
  readonly restart: ReturnType<typeof vi.fn<ConfigurationApi['requestRestart']>>;
  readonly platform: ReturnType<typeof vi.fn<ConfigurationApi['getPlatform']>>;
}

function harness(options: {
  validation?: ConfigValidation;
  saved?: ConfigSaved | Error;
  restartAvailable?: boolean;
  language?: string;
} = {}): Harness {
  const validate = vi.fn<ConfigurationApi['validateConfigSection']>(() =>
    Promise.resolve(options.validation ?? { valid: true, issues: [] }),
  );
  const save = vi.fn<ConfigurationApi['saveConfigSection']>(() => {
    const outcome = options.saved ?? { revision: '00ab-2', changedSections: [], restartPending: [], warnings: [] };
    return outcome instanceof Error ? Promise.reject(outcome) : Promise.resolve(outcome);
  });
  const restart = vi.fn<ConfigurationApi['requestRestart']>(() => Promise.resolve({ restarting: true }));
  const platform = vi.fn<ConfigurationApi['getPlatform']>(() => Promise.resolve(PLATFORM));
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(document(options.language)),
    getConfigSchema: () => Promise.resolve(SCHEMA),
    getRestartCapability: () => Promise.resolve({ available: options.restartAvailable ?? false }),
    validateConfigSection: validate,
    saveConfigSection: save,
    requestRestart: restart,
    getPlatform: platform,
    getSatellites: () => Promise.resolve(SATELLITES),
    getSdrDevices: () => Promise.reject(new Error('the SDR devices are not read by this test')),
    rescanSdrDevices: () => Promise.reject(new Error('the SDR devices are not read by this test')),
    getSdrCapabilities: () => Promise.reject(new Error('the SDR devices are not read by this test')),
    probeSdrDevice: () => Promise.reject(new Error('the SDR devices are not read by this test')),
    testRemoteSource: () => Promise.reject(new Error('the remote sources are not tested by this test')),
    getPlugins: () => Promise.reject(new Error('the plugins are not read by this test')),
    getPlugin: () => Promise.reject(new Error('the plugins are not read by this test')),
    getPipelines: () => Promise.reject(new Error('the pipelines are not read by this test')),
    commandPipeline: () => Promise.reject(new Error('the pipelines are not commanded by this test')),
  };
  return { api, save, validate, restart, platform };
}

const NO_SOCKET = { subscribe: () => () => undefined };

/** The retention panel of the Storage section has its own tests (`retention.test.tsx`). */
const NO_RETENTION: RetentionApi = {
  getRetention: () =>
    Promise.resolve({ state: 'Stopped', reason: null, runningPolicy: null, nextRun: null, intervalMinutes: 60, compactionVerifyFailed: 0, policies: [] }),
  getRetentionRuns: () => Promise.resolve({ items: [], total: 0, nextCursor: null }),
  saveRetentionPolicy: () => Promise.reject(new Error('not used by this test')),
  removeRetentionPolicy: () => Promise.reject(new Error('not used by this test')),
  previewRetentionPolicy: () => Promise.reject(new Error('not used by this test')),
  enableRetentionPolicy: () => Promise.reject(new Error('not used by this test')),
  disableRetentionPolicy: () => Promise.reject(new Error('not used by this test')),
  runRetentionPolicy: () => Promise.reject(new Error('not used by this test')),
  getRetentionProductTypes: () => Promise.resolve({ items: [] }),
  getRetentionSatellites: () => Promise.resolve({ profiles: [] } as never),
  getRetentionRules: () => Promise.resolve({ rules: [] } as never),
};

const settle = () => act(async () => { await Promise.resolve(); await Promise.resolve(); });

async function open(h: Harness, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <ConfigurationPage api={h.api} socket={NO_SOCKET} retention={NO_RETENTION} />
    </TestProviders>,
  );
  await settle();
}

const go = async (name: string) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};

const press = async (name: string) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
  await settle();
};

describe('the field model', () => {
  const byKey = (key: string) => FIELDS.find((f) => f.key === key) as ConfigField;
  // Kinds no option of the current schema uses, kept valid by the metadata contract.
  const flag = field('example.flag', { type: 'boolean' }, { default: false });
  const networks = field('example.networks', { type: 'networkList' }, {
    default: [],
    maxItems: 64,
    items: { key: null, value: item('cidr') },
  });

  it('shows each kind of value as the text or flag of its control', () => {
    expect(toDraft(byKey('network.port'), 8790)).toBe('8790');
    expect(toDraft(flag, true)).toBe(true);
    expect(toDraft(networks, ['a', 'b'])).toEqual(['a', 'b']);
    expect(toDraft(byKey('network.allowedHosts'), ['a', 'b'])).toEqual(['a', 'b']);
    expect(toDraft(byKey('processing.profileOverrides'), { fftMaxSize: 4096, mergePipelineSegments: true })).toEqual([
      { key: 'fftMaxSize', value: '4096' },
      { key: 'mergePipelineSegments', value: true },
    ]);
    expect(toDraft(byKey('general.dataDir'), undefined)).toBe('');
  });

  it('reads the drafts back and only refuses what has not the shape of the value', () => {
    const notInteger = { ok: false, problems: [{ row: null, reason: 'notInteger' }] };
    expect(fromDraft(byKey('network.port'), ' 9001 ')).toEqual({ ok: true, value: 9001 });
    expect(fromDraft(byKey('network.port'), '90.5')).toEqual(notInteger);
    expect(fromDraft(byKey('network.port'), '')).toEqual(notInteger);
    expect(fromDraft(networks, ['a', ' b '])).toEqual({ ok: true, value: ['a', 'b'] });
    expect(fromDraft(byKey('network.allowedHosts'), ['a', ' '])).toEqual({
      ok: false,
      problems: [{ row: 1, reason: 'emptyRow' }],
    });
    const overrides = byKey('processing.profileOverrides');
    expect(fromDraft(overrides, [{ key: 'x', value: '1' }, { key: 'y', value: false }])).toEqual({ ok: true, value: { x: 1, y: false } });
    expect(fromDraft(overrides, [{ key: '', value: '1' }, { key: 'x', value: 'high' }, { key: 'y', value: '2' }, { key: 'y', value: '3' }])).toEqual({
      ok: false,
      problems: [
        { row: 0, reason: 'missingKey' },
        { row: 1, reason: 'notInteger' },
        { row: 3, reason: 'duplicateKey' },
      ],
    });
    expect(fromDraft(byKey('general.dataDir'), ' /srv/data ')).toEqual({ ok: true, value: '/srv/data' });
    expect(fromDraft(flag, false)).toEqual({ ok: true, value: false });
  });

  it('edits the SDR device entries with the device editor, not as text', () => {
    const devices = field('sdr.devices', { type: 'sdrDevices' }, { default: {}, restartRequired: false });
    const entries = { 'airspy:sn:A1': { connectAtStartup: true } };
    expect(editorOf(devices)).toBe('sdrDevices');
    expect(toDraft(devices, entries)).toEqual(entries);
    expect(toDraft(devices, undefined)).toEqual({});
    expect(fromDraft(devices, entries)).toEqual({ ok: true, value: entries });
    expect(fromDraft(devices, {})).toEqual({ ok: true, value: {} });
    // An entry the form could not complete (a number the receiver does not accept) is not saved.
    const incomplete = { 'airspy:sn:A1': { reconnect: { enabled: true, initialIntervalMs: null, maxIntervalMs: 30000 } } };
    expect(fromDraft(devices, incomplete)).toEqual({ ok: false, problems: [{ row: null, reason: 'incompleteDevice' }] });
  });

  it('does not offer a text control for the playback files when the server sent no entry metadata', () => {
    const files = field('sdr.playbackFiles', { type: 'sdrPlaybackFiles' }, { default: {}, restartRequired: true });
    const entries = { 'a.raw': { path: 'playback/a.raw', format: 'cs16', sampleRate: 2048000, frequencyHz: 137100000 } };
    expect(editorOf(files)).toBe('unavailable');
    // The stored value is kept as it is; nothing typed can replace it.
    expect(toDraft(files, entries)).toEqual(entries);
    expect(fromDraft(files, entries)).toEqual({ ok: true, value: entries });
  });

  it('keeps the quality history object as it is: no control replaces it', () => {
    const history = field('monitoring.qualityHistory', { type: 'qualityHistory' }, { default: {}, restartRequired: false });
    const stored = { enabled: false, prefixes: ['pipeline.'], keepDays: 7 };
    expect(editorOf(history)).toBe('retention');
    expect(fromDraft(history, toDraft(history, stored))).toEqual({ ok: true, value: stored });
  });

  it('keeps the watermark object as it is: the panel edits it, the form model passes it through', () => {
    const watermark = field('images.watermark', { type: 'watermark' }, { default: {}, restartRequired: false });
    const stored = { scope: 'publicGallery', text: { content: '{time}' } };
    expect(editorOf(watermark)).toBe('watermark');
    expect(fromDraft(watermark, toDraft(watermark, stored))).toEqual({ ok: true, value: stored });
  });

  it('edits the pipeline instances as rows of a form, not as JSON', () => {
    const instances = field('pipelines.instances', { type: 'pipelineInstances' }, { default: {}, restartRequired: true });
    const entries = {
      main: {
        plugin: 'catalog',
        pipeline: 'catalog-chain',
        source: { file: 'a.raw' },
        satellite: null,
        parameters: {},
        autostart: true,
      },
    };
    expect(editorOf(instances)).toBe('pipelineInstances');
    const rows = toDraft(instances, entries);
    expect(Array.isArray(rows)).toBe(true);
    expect(fromDraft(instances, rows)).toEqual({ ok: true, value: entries });
    expect(toDraft(instances, undefined)).toEqual([]);
  });

  it('compares plain JSON values', () => {
    expect(sameValue({ a: [1] }, { a: [1] })).toBe(true);
    expect(sameValue(1, '1')).toBe(false);
  });
});

describe('issue messages', () => {
  const t = ((key: string, values?: Record<string, string | number>) => `${key}|${JSON.stringify(values ?? {})}`) as never;

  it('use the translated text of the code with the parameters of the rule', () => {
    expect(issueMessage({ code: 'config.out_of_range', params: { minimum: 1, maximum: 65535 } }, t)).toBe(
      'configIssue.outOfRange|{"minimum":1,"maximum":65535}',
    );
    expect(issueMessage({ code: 'config.not_allowed_value', params: { allowed: ['a', 'b'] } }, t)).toContain('"allowed":"a, b"');
  });

  it('fall back to the message of the server, then to a generic text, for an unknown code', () => {
    expect(issueMessage({ code: 'config.new_rule' }, t, 'English text')).toBe('English text');
    expect(issueMessage({ code: 'config.new_rule' }, t)).toBe('configIssue.generic|{}');
  });
});

describe('the response guards', () => {
  it('accept the shapes of the API and refuse the others', () => {
    expect(isConfigSchema(SCHEMA)).toBe(true);
    expect(isConfigSchema({ ...SCHEMA, fields: [{ key: 'x' }] })).toBe(false);
    expect(isConfigDocument(document())).toBe(true);
    expect(isConfigDocument({ revision: 1 })).toBe(false);
    expect(isConfigValidation({ valid: false, issues: [{ path: 'a.b', code: 'c', params: {}, severity: 'error' }] })).toBe(true);
    expect(isConfigValidation({ valid: true, issues: [{ path: 1 }] })).toBe(false);
    expect(isConfigSaved({ revision: 'r', changedSections: [], restartPending: [], warnings: [] })).toBe(true);
    expect(isConfigSaved({ revision: 'r' })).toBe(false);
  });
});

describe('the Configuration page', () => {
  it('lists the fourteen sections and the simple setup, and shows Not Implemented for those without options', async () => {
    await open(harness());
    const nav = screen.getByRole('navigation', { name: 'Configuration sections' });
    // The Advanced mode shows everything, the simple Reception setup included.
    expect(within(nav).getAllByRole('button')).toHaveLength(14);
    await go('SDR');
    expect(screen.getByText('Not Implemented')).toBeInTheDocument();
    expect(screen.getByText('This section has no editable option in this version.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
  });

  it('does not list Pipelines and Alerts: the receptions and the alerts are edited in their own screens (owner correction 2026-12-24)', async () => {
    await open(harness());
    const nav = screen.getByRole('navigation', { name: 'Configuration sections' });
    expect(within(nav).queryByRole('button', { name: 'Pipelines' })).toBeNull();
    expect(within(nav).queryByRole('button', { name: 'Alerts' })).toBeNull();
    expect(within(nav).getByRole('button', { name: 'Satellite support' })).toBeInTheDocument();
    expect(within(nav).queryByRole('button', { name: 'Plugins' })).toBeNull();
  });

  it('generates a control for each kind of field, with the unit, range, default and flags', async () => {
    await open(harness());
    // General: a path and an enumeration; both need a restart.
    expect(screen.getByRole('textbox', { name: /Data directory/ })).toHaveValue('data');
    expect(screen.getByRole('combobox', { name: /Log level/ })).toHaveValue('information');
    await go('Network');
    expect(screen.getByRole('textbox', { name: /Listen address/ })).toHaveValue('127.0.0.1');
    const port = screen.getByRole('textbox', { name: /^Port/ });
    expect(port).toHaveValue('8790');
    expect(screen.getByText(/Accepted: 1 to 65,535\./)).toBeInTheDocument();
    expect(screen.getByRole('group', { name: /Allowed host names/ })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Host name 1' })).toHaveValue('station.local');
    expect(screen.getByRole('textbox', { name: 'Host name 2' })).toHaveValue('sat.example.org');
    expect(screen.getAllByText('Needs a restart').length).toBeGreaterThan(0);
    await go('Processing');
    expect(screen.getByText('Affects the reception')).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Parameter of entry 1' })).toHaveValue('fftMaxSize');
    expect(screen.getByRole('textbox', { name: 'Value of entry 1' })).toHaveValue('4096');
    await go('Interface');
    expect(screen.queryByText('Needs a restart')).toBeNull();
  });

  it('shows the products directory in Storage and saves a new one without a restart', async () => {
    const h = harness();
    await open(h);
    await go('Storage');
    const directory = screen.getByRole('textbox', { name: /Products directory/ });
    expect(directory).toHaveValue('products');
    // A flag of the kept-files group is a check box.
    expect(screen.getByRole('checkbox', { name: /^Other files/ })).not.toBeChecked();
    expect(screen.getByText(/Applies when a reception starts and no other is running/)).toBeInTheDocument();
    expect(screen.queryByText('Needs a restart')).toBeNull();
    fireEvent.change(directory, { target: { value: '/srv/weather/products' } });
    await press('Save');
    expect(h.save).toHaveBeenCalledTimes(1);
    const [section, values] = h.save.mock.calls[0] ?? [];
    expect(section).toBe('storage');
    expect(values).toEqual({ productsDir: '/srv/weather/products', keepOtherFiles: false });
  });

  it('shows the database engine and a free text field for the server host, and saves them', async () => {
    const h = harness();
    await open(h);
    await go('Database');
    const engine = screen.getByRole('combobox', { name: /Database engine/ });
    expect(engine).toHaveValue('sqlite');
    const host = screen.getByRole('textbox', { name: /Server host/ });
    expect(host).toHaveValue('');
    expect(screen.getAllByText('Needs a restart').length).toBeGreaterThan(0);
    fireEvent.change(host, { target: { value: 'db.example.org' } });
    await press('Save');
    const [section, values] = h.save.mock.calls[0] ?? [];
    expect(section).toBe('database');
    expect(values).toEqual({ backend: 'sqlite', host: 'db.example.org' });
  });

  it('restores the default of a field', async () => {
    await open(harness());
    await go('Network');
    const port = screen.getByRole('textbox', { name: /^Port/ });
    fireEvent.change(port, { target: { value: '9001' } });
    fireEvent.click(screen.getByRole('button', { name: 'Restore the default of Port' }));
    expect(port).toHaveValue('8790');
  });

  it('saves a section with the revision it read and says what needs a restart', async () => {
    const h = harness({ saved: { revision: '00ab-2', changedSections: ['network'], restartPending: ['network.port'], warnings: [] } });
    await open(h);
    await go('Network');
    fireEvent.change(screen.getByRole('textbox', { name: /^Port/ }), { target: { value: '9001' } });
    await press('Save');
    expect(h.validate).toHaveBeenCalledWith('network', expect.objectContaining({ port: 9001 }));
    expect(h.save).toHaveBeenCalledTimes(1);
    const [section, values, revision] = h.save.mock.calls[0] ?? [];
    expect(section).toBe('network');
    expect(revision).toBe('00ab-1');
    expect(values).toEqual({ listenAddress: '127.0.0.1', port: 9001, allowedHosts: ['station.local', 'sat.example.org'] });
    expect(screen.getByText('Configuration saved.')).toBeInTheDocument();
    expect(screen.getByText('A restart is needed')).toBeInTheDocument();
    expect(screen.getAllByText('Port').length).toBeGreaterThan(0);
    expect(screen.getByText(/cannot restart the application from the interface/)).toBeInTheDocument();
  });

  it('refuses a value that is not a whole number without asking the server', async () => {
    const h = harness();
    await open(h);
    await go('Network');
    fireEvent.change(screen.getByRole('textbox', { name: /^Port/ }), { target: { value: 'abc' } });
    await press('Save');
    expect(screen.getByText('Enter a whole number.')).toBeInTheDocument();
    expect(h.validate).not.toHaveBeenCalled();
    expect(h.save).not.toHaveBeenCalled();
  });

  it('shows the problems the server finds next to each field and saves nothing', async () => {
    const h = harness({
      validation: {
        valid: false,
        issues: [
          { path: 'network.port', code: 'config.out_of_range', params: { minimum: 1, maximum: 65535 }, severity: 'error' },
          { path: 'network.allowedHosts[1]', code: 'config.invalid_format', params: {}, severity: 'error' },
        ],
      },
    });
    await open(h);
    await go('Network');
    await press('Save');
    // Beside the field, and in the notice where the person pressed Save (task 447).
    expect(screen.getByRole('textbox', { name: /^Port/ })).toHaveAccessibleDescription(/The number is outside the accepted range/);
    expect(screen.getByText(/^Not saved\. The number is outside the accepted range/).closest('.toast')).toHaveClass('error');
    // The problem of the second host name is shown on its row.
    const second = screen.getByRole('textbox', { name: 'Host name 2' });
    expect(second).toBeInvalid();
    expect(second).toHaveAccessibleDescription('The value does not have the required format.');
    expect(screen.getByRole('textbox', { name: 'Host name 1' })).toBeValid();
    expect(screen.getByText('Correct the marked entries.')).toBeInTheDocument();
    expect(h.save).not.toHaveBeenCalled();
  });

  it('shows the field problems of a refused save', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'config.validation_failed',
      message: 'The configuration is not valid.',
      status: 400,
      errorClass: 'invalid_input',
      requestId: 'REQ-1',
      fields: [{ field: 'network.listenAddress', code: 'config.invalid_format', message: 'x' }],
    });
    const h = harness({ saved: refused });
    await open(h);
    await go('Network');
    await press('Save');
    expect(screen.getByText('The value does not have the required format.')).toBeInTheDocument();
  });

  it('asks for confirmation before saving a change that affects the reception', async () => {
    const h = harness();
    await open(h);
    await go('Processing');
    fireEvent.change(screen.getByRole('textbox', { name: 'Value of entry 1' }), { target: { value: '2048' } });
    await press('Save');
    expect(h.save).not.toHaveBeenCalled();
    const dialog = screen.getByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await settle();
    expect(h.save).not.toHaveBeenCalled();
    await press('Save');
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Save the change' }));
    await settle();
    expect(h.save).toHaveBeenCalledTimes(1);
    expect(h.save.mock.calls[0]?.[1]).toEqual({ profileOverrides: { fftMaxSize: 2048 } });
  });

  it('does not ask for confirmation when the reception-affecting field did not change', async () => {
    const h = harness();
    await open(h);
    await go('Processing');
    await press('Save');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(h.save).toHaveBeenCalledTimes(1);
  });

  it('explains a stale revision and loads the current configuration on request', async () => {
    const conflict = new ApiClientError({
      kind: 'api',
      code: 'config.stale_revision',
      message: 'stale',
      status: 409,
      errorClass: 'conflict',
      requestId: 'REQ-2',
    });
    const h = harness({ saved: conflict });
    const reads = vi.spyOn(h.api, 'getConfig');
    await open(h);
    await go('Network');
    await press('Save');
    expect(screen.getByText('The configuration changed meanwhile')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Load the current configuration' }));
    await settle();
    expect(reads).toHaveBeenCalledTimes(2);
    expect(screen.queryByText('The configuration changed meanwhile')).toBeNull();
  });

  it('applies a saved interface language at once', async () => {
    const h = harness();
    await open(h);
    await go('Interface');
    fireEvent.change(screen.getByRole('combobox', { name: /Interface language/ }), { target: { value: 'pt-BR' } });
    await press('Save');
    expect(h.save.mock.calls[0]?.[1]).toEqual({ language: 'pt-BR' });
    expect(screen.getByRole('navigation', { name: 'Seções da configuração' })).toBeInTheDocument();
  });

  it('offers the restart only when the platform can do it, after a confirmation', async () => {
    const h = harness({
      restartAvailable: true,
      saved: { revision: '00ab-2', changedSections: ['network'], restartPending: ['network.port'], warnings: [] },
    });
    await open(h);
    await go('Network');
    await press('Save');
    fireEvent.click(screen.getByRole('button', { name: 'Restart the application' }));
    await settle();
    expect(h.restart).not.toHaveBeenCalled();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Restart the application' }));
    await settle();
    expect(h.restart).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: 'Restarting…' })).toBeDisabled();
  });

  it('shows the error pattern when the configuration cannot be read', async () => {
    const h = harness();
    h.api.getConfig = () => Promise.reject(new Error('down'));
    await open(h);
    expect(screen.getAllByRole('alert').some((element) => element.classList.contains('error'))).toBe(true);
  });

  it('is in Brazilian Portuguese', async () => {
    await open(harness(), 'pt-BR');
    expect(screen.getByRole('navigation', { name: 'Seções da configuração' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /Diretório de dados/ })).toBeInTheDocument();
    await go('Rede');
    expect(screen.getByText(/Aceito: 1 a 65\.535\./)).toBeInTheDocument();
    expect(screen.getAllByText('Exige reinício').length).toBeGreaterThan(0);
    await go('SDR');
    expect(screen.getByText('Esta seção não tem opção editável nesta versão.')).toBeInTheDocument();
  });

  it('has no accessibility violation in both themes', async () => {
    const h = harness();
    await expectAccessibleInBothThemes(
      <TestProviders>
        <ConfigurationPage api={h.api} retention={NO_RETENTION} />
      </TestProviders>,
    );
  });
});

describe('Configuration permissions', () => {
  it('shows the values without the Save button to a user who cannot change the configuration', async () => {
    const h = harness();
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['config.view'])}>
          <ConfigurationPage api={h.api} socket={NO_SOCKET} retention={NO_RETENTION} />
        </PermissionsProvider>
      </TestProviders>,
    );
    await settle();
    await go('Storage');
    expect(screen.getByRole('textbox', { name: /Products directory/ })).toHaveValue('products');
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
  });
});
