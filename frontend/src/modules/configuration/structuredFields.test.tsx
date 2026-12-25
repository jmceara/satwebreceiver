// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import platformSample from '../../../../tests/data/api/system-platform.json';
import satellitesSample from '../../../../tests/data/api/satellites-list.json';
import { ApiClientError } from '../../api/errors';
import { isConfigSchema, isPlatformReport, isSatelliteList } from '../../api/guards';
import type { ConfigDocument, ConfigField, ConfigSchema, PlatformReport, SatelliteList } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { INTERFACE_MODE_KEY } from '../../shared/interfaceMode';
import { accessibilityViolations } from '../../test/axe';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';
import { editorOf, fromDraft, locateProblem, toDraft } from './fieldModel';

beforeEach(() => {
  window.localStorage.clear();
  // These tests exercise the advanced editors; the simple setup has its own tests.
  window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
});

if (!isConfigSchema(schemaSample) || !isPlatformReport(platformSample) || !isSatelliteList(satellitesSample)) {
  throw new Error('unexpected sample');
}
/** The metadata the backend serves (`tests/data/api/config-schema.json`, checked by its contract test). */
const SCHEMA: ConfigSchema = schemaSample;
const PLATFORM: PlatformReport = platformSample;
const SATELLITES: SatelliteList = satellitesSample;

const byKey = (key: string): ConfigField => {
  const found = SCHEMA.fields.find((field) => field.key === key);
  if (found === undefined) throw new Error(key);
  return found;
};

/**
 * A field of the `networkList` kind made for these tests: the metadata contract keeps the kind, and
 * `network.trustedProxies` (task 124) is the one option that has it.
 */
const NETWORK_LIST: ConfigField = {
  ...byKey('network.allowedHosts'),
  key: 'example.networks',
  kind: { type: 'networkList' },
  items: { key: null, value: { kind: 'cidr', choices: null, minimum: null, maximum: null, maxLength: null, unit: null } },
};

const fieldOf = (key: string): ConfigField => (key === NETWORK_LIST.key ? NETWORK_LIST : byKey(key));

/**
 * The parsers of the text editors replaced by task 203, kept here as the reference: the converted
 * editors must save the same JSON value for the same entries.
 */
function legacyValue(field: ConfigField, text: string): unknown {
  const lines = text.split(/\r?\n/).map((line) => line.trim()).filter((line) => line !== '');
  const pairs = lines.map((line) => [line.slice(0, line.indexOf('=')).trim(), line.slice(line.indexOf('=') + 1).trim()] as const);
  switch (field.kind.type) {
    case 'networkList':
    case 'hostNameList':
      return lines;
    case 'profileOverrides':
      return Object.fromEntries(pairs.map(([name, raw]) => [name, raw === 'true' || raw === 'false' ? raw === 'true' : Number(raw)]));
    case 'satelliteSelection':
      return Object.fromEntries(pairs);
    case 'satelliteFrequencyOverrides':
      return Object.fromEntries(pairs.map(([name, raw]) => [name, Number(raw)]));
    default:
      throw new Error(field.key);
  }
}

describe('the converted fields', () => {
  it('leave no field on a text control', () => {
    // ADR-018: every option has a typed control; the JSON fallback is gone (task 207 replaced the last one).
    const unusable = SCHEMA.fields.filter((field) => editorOf(field) === 'unavailable').map((field) => field.key);
    expect(unusable).toEqual([]);
    expect(editorOf(byKey('pipelines.instances'))).toBe('pipelineInstances');
    expect(editorOf(byKey('sdr.playbackFiles'))).toBe('playbackFiles');
    expect(editorOf(byKey('sdr.devices'))).toBe('sdrDevices');
    expect(SCHEMA.metadataVersion).toBe(4);
    expect(editorOf(NETWORK_LIST)).toBe('list');
    expect(editorOf(byKey('network.allowedHosts'))).toBe('list');
    for (const key of ['processing.profileOverrides', 'satellites.selection', 'satellites.frequencyOverrides']) {
      expect(editorOf(byKey(key)), key).toBe('map');
    }
    // A server of metadata version 1 sends no items: its maps get no control (never a text area).
    const version1 = Object.fromEntries(
      Object.entries(byKey('satellites.selection')).filter(([name]) => name !== 'items'),
    ) as unknown as ConfigField;
    expect(editorOf(version1)).toBe('unavailable');
  });

  it.each([
    ['example.networks', '127.0.0.0/8\n::1/128\n 192.168.0.0/16 '],
    ['network.allowedHosts', 'station.local\nsat.example.org'],
    ['processing.profileOverrides', 'fftMaxSize=4096\nmergePipelineSegments=true\npoolBlockCount=128'],
    ['satellites.selection', 'default=example-geo-1\nsecond = silent-1'],
    ['satellites.frequencyOverrides', 'example-geo-1/main=1694100000\nsilent-1/backup=1700500123'],
  ])('%s round-trips to the value the previous editor saved', (key, text) => {
    const field = fieldOf(key);
    const previous = legacyValue(field, text);
    const draft = toDraft(field, previous);
    expect(typeof draft).not.toBe('string');
    expect(fromDraft(field, draft)).toEqual({ ok: true, value: previous });
  });

  it('place each problem of the server on its field and row', () => {
    const fields = SCHEMA.fields.filter((field) => field.key.startsWith('satellites.') || field.key.startsWith('network.'));
    const drafts = {
      'satellites.frequencyOverrides': [
        { key: 'example-geo-1/main', value: 1 },
        { key: 'silent-1/backup', value: 2 },
      ],
      'network.allowedHosts': ['a', 'b'],
    };
    expect(locateProblem('satellites.frequencyOverrides.silent-1/backup', fields, drafts)).toEqual({
      field: 'satellites.frequencyOverrides',
      row: 1,
    });
    expect(locateProblem('satellites.frequencyOverrides', fields, drafts)).toEqual({ field: 'satellites.frequencyOverrides', row: null });
    expect(locateProblem('satellites.frequencyOverrides.unknown/key', fields, drafts)).toEqual({
      field: 'satellites.frequencyOverrides',
      row: null,
    });
    expect(locateProblem('network.allowedHosts[1]', fields, drafts)).toEqual({ field: 'network.allowedHosts', row: 1 });
    expect(locateProblem('network.port', fields, drafts)).toEqual({ field: 'network.port', row: null });
    expect(locateProblem('general.dataDir', fields, drafts)).toBeNull();
    // The server cuts a key at 64 characters.
    const long = `${'a'.repeat(64)}/${'b'.repeat(10)}`;
    expect(
      locateProblem(`satellites.frequencyOverrides.${long.slice(0, 64)}`, fields, {
        'satellites.frequencyOverrides': [{ key: long, value: 1 }],
      }),
    ).toEqual({ field: 'satellites.frequencyOverrides', row: 0 });
  });
});

function configDocument(settings: Record<string, unknown> = {}): ConfigDocument {
  return {
    revision: '00ab-1',
    restartPending: [],
    settings: {
      network: { listenAddress: '127.0.0.1', port: 8790, allowedHosts: [], https: 'off', certificateFile: '', privateKeyFile: '', httpRedirectPort: 0, phoneHttpsPort: 8791, trustedProxies: [] },
      processing: { profileOverrides: { fftMaxSize: 4096 } },
      satellites: { selection: { default: 'example-geo-1' }, frequencyOverrides: { 'example-geo-1/main': 1_694_100_000 } },
      ...settings,
    },
  };
}

function harness(options: { platform?: () => Promise<PlatformReport>; satellites?: () => Promise<SatelliteList>; saved?: Error } = {}) {
  const save = vi.fn<ConfigurationApi['saveConfigSection']>(() =>
    options.saved !== undefined
      ? Promise.reject(options.saved)
      : Promise.resolve({ revision: '00ab-2', changedSections: [], restartPending: [], warnings: [] }),
  );
  const validate = vi.fn<ConfigurationApi['validateConfigSection']>(() => Promise.resolve({ valid: true, issues: [] }));
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(configDocument()),
    getConfigSchema: () => Promise.resolve(SCHEMA),
    getRestartCapability: () => Promise.resolve({ available: false }),
    validateConfigSection: validate,
    saveConfigSection: save,
    requestRestart: () => Promise.resolve({ restarting: true }),
    getPlatform: options.platform ?? (() => Promise.resolve(PLATFORM)),
    getSatellites: options.satellites ?? (() => Promise.resolve(SATELLITES)),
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
  return { api, save, validate };
}

const NO_SOCKET = { subscribe: () => () => undefined };

const settle = () =>
  act(async () => {
    for (let step = 0; step < 4; step += 1) await Promise.resolve();
  });

async function open(api: ConfigurationApi, section: string, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <ConfigurationPage api={api} socket={NO_SOCKET} />
    </TestProviders>,
  );
  await settle();
  fireEvent.click(screen.getByRole('button', { name: section }));
  await settle();
}

/** Saves, confirming the change that affects the reception when asked. */
async function save() {
  fireEvent.click(screen.getByRole('button', { name: /^(Save|Salvar)$/ }));
  await settle();
  const dialog = screen.queryByRole('dialog');
  if (dialog !== null) {
    fireEvent.click(within(dialog).getByRole('button', { name: /Save the change|Salvar a alteração/ }));
    await settle();
  }
}

describe('the performance profile overrides', () => {
  it('choose a parameter of the profile and show its unit, range and profile value', async () => {
    const h = harness();
    await open(h.api, 'Processing');
    const parameter = screen.getByRole('combobox', { name: 'Parameter of entry 1' });
    expect(parameter).toHaveValue('fftMaxSize');
    expect(within(parameter).getAllByRole('option')).toHaveLength(PLATFORM.profile.parameters.length);
    const fft = PLATFORM.profile.parameters.find((item) => item.key === 'fftMaxSize');
    expect(fft?.profileValue).toBe(8192);
    expect(
      screen.getByText('Unit: bins. Accepted: 256 to 65,536. A power of two. Profile value: 8,192.'),
    ).toBeInTheDocument();
  });

  it('give a flag parameter an on/off control and save typed values', async () => {
    const h = harness();
    await open(h.api, 'Processing');
    fireEvent.click(screen.getByRole('button', { name: 'Add an entry' }));
    fireEvent.change(screen.getByRole('combobox', { name: 'Parameter of entry 2' }), { target: { value: 'mergePipelineSegments' } });
    const flag = screen.getByRole('combobox', { name: 'Value of entry 2' });
    expect(flag).toHaveValue('false');
    fireEvent.change(flag, { target: { value: 'true' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add an entry' }));
    fireEvent.change(screen.getByRole('combobox', { name: 'Parameter of entry 3' }), { target: { value: 'poolBlockCount' } });
    // A number parameter starts from the profile value.
    expect(screen.getByRole('textbox', { name: 'Value of entry 3' })).toHaveValue('64');
    await save();
    expect(h.save.mock.calls[0]?.[1]).toEqual({ profileOverrides: { fftMaxSize: 4096, mergePipelineSegments: true, poolBlockCount: 64 } });
  });

  it('refuse an entry without a parameter on its row, without asking the server', async () => {
    const h = harness();
    await open(h.api, 'Processing');
    fireEvent.click(screen.getByRole('button', { name: 'Add an entry' }));
    await save();
    expect(screen.getByRole('combobox', { name: 'Parameter of entry 2' })).toHaveAccessibleDescription('Choose the key of this entry.');
    expect(h.validate).not.toHaveBeenCalled();
  });

  it('show the loading and error states while the parameters are not known', async () => {
    let fail: (error: Error) => void = () => undefined;
    const pending = new Promise<PlatformReport>((_, reject) => {
      fail = reject;
    });
    const h = harness({ platform: () => pending });
    await open(h.api, 'Processing');
    expect(screen.queryByRole('combobox', { name: 'Parameter of entry 1' })).toBeNull();
    expect(within(screen.getByRole('group', { name: /Performance profile overrides/ })).getByRole('status')).toBeInTheDocument();
    await act(async () => {
      fail(new Error('down'));
      await pending.catch(() => undefined);
    });
    await settle();
    expect(screen.queryByRole('combobox', { name: 'Parameter of entry 1' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('the satellite options', () => {
  it('choose the pipeline and the satellite profile from the Satellite Manager', async () => {
    const h = harness();
    await open(h.api, 'Satellites');
    const selection = screen.getByRole('group', { name: /Active satellite per pipeline/ });
    const pipeline = within(selection).getByRole('combobox', { name: 'Pipeline of entry 1' });
    expect(pipeline).toHaveValue('default');
    const profile = within(selection).getByRole('combobox', { name: 'Satellite profile of entry 1' });
    expect(profile).toHaveValue('example-geo-1');
    fireEvent.change(profile, { target: { value: 'silent-1' } });
    // The only pipeline is used: no other entry can be added.
    expect(within(selection).getByRole('button', { name: 'Add an entry' })).toBeDisabled();
    await save();
    expect(h.save.mock.calls[0]?.[1]).toEqual({
      selection: { default: 'silent-1' },
      frequencyOverrides: { 'example-geo-1/main': 1_694_100_000 },
    });
  });

  it('keep a stored profile that is no longer loaded, marked as not available', async () => {
    const h = harness();
    h.api.getConfig = () => Promise.resolve(configDocument({ satellites: { selection: { default: 'retired-1' }, frequencyOverrides: {} } }));
    await open(h.api, 'Satellites');
    const selection = screen.getByRole('group', { name: /Active satellite per pipeline/ });
    const profile = within(selection).getByRole('combobox', { name: 'Satellite profile of entry 1' });
    expect(profile).toHaveValue('retired-1');
    expect(within(profile).getByRole('option', { name: 'retired-1 (not available)' })).toBeInTheDocument();
  });

  it('edit a frequency override in MHz with the verified frequency and a reset to it', async () => {
    const h = harness();
    await open(h.api, 'Satellites');
    const overrides = screen.getByRole('group', { name: /Satellite frequency overrides/ });
    const frequency = within(overrides).getByRole('textbox', { name: 'Frequency of entry 1' });
    expect(frequency).toHaveValue('1694.1');
    expect(within(overrides).getByText('Verified frequency: 1700 MHz.')).toBeInTheDocument();
    // The limits in hertz of the option are not repeated next to an input in megahertz.
    expect(overrides).not.toHaveTextContent('Unit: Hz.');
    fireEvent.click(within(overrides).getByRole('button', { name: 'Use the verified frequency in entry 1' }));
    expect(frequency).toHaveValue('1700');

    // A new override: profile, then one of its transmissions, which brings its verified frequency.
    fireEvent.click(within(overrides).getByRole('button', { name: 'Add an entry' }));
    const transmission = within(overrides).getByRole('combobox', { name: 'Transmission of entry 2' });
    expect(transmission).toBeDisabled();
    fireEvent.change(within(overrides).getByRole('combobox', { name: 'Satellite profile of entry 2' }), { target: { value: 'example-geo-1' } });
    // The transmission already overridden by entry 1 cannot be chosen again.
    expect(within(transmission).getByRole('option', { name: 'main' })).toBeDisabled();
    fireEvent.change(transmission, { target: { value: 'backup' } });
    const second = within(overrides).getByRole('textbox', { name: 'Frequency of entry 2' });
    expect(second).toHaveValue('1700.5');
    fireEvent.change(second, { target: { value: '1700.4995' } });
    await save();
    expect(h.save.mock.calls[0]?.[1]).toEqual({
      selection: { default: 'example-geo-1' },
      frequencyOverrides: { 'example-geo-1/main': 1_700_000_000, 'example-geo-1/backup': 1_700_499_500 },
    });
  });

  it('refuse a frequency that is not one, on its row', async () => {
    const h = harness();
    await open(h.api, 'Satellites');
    fireEvent.change(screen.getByRole('textbox', { name: 'Frequency of entry 1' }), { target: { value: '1694.1.2' } });
    await save();
    expect(screen.getByRole('textbox', { name: 'Frequency of entry 1' })).toHaveAccessibleDescription(
      'Enter a frequency in MHz (up to 6 decimals) or kHz (up to 3 decimals).',
    );
    expect(h.validate).not.toHaveBeenCalled();
  });

  it('show the problem of a refused save on the row of its key', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'config.validation_failed',
      message: 'The configuration is not valid.',
      status: 400,
      errorClass: 'invalid_input',
      requestId: 'REQ-1',
      fields: [{ field: 'satellites.frequencyOverrides.example-geo-1/main', code: 'config.out_of_range', message: 'x' }],
    });
    const h = harness({ saved: refused });
    await open(h.api, 'Satellites');
    await save();
    const frequency = screen.getByRole('textbox', { name: 'Frequency of entry 1' });
    expect(frequency).toBeInvalid();
    expect(frequency).toHaveAccessibleDescription(/outside the accepted range/);
    expect(screen.queryByText('The configuration was not saved')).toBeNull();
  });

  it('show the error state when the satellites cannot be read', async () => {
    const h = harness({ satellites: () => Promise.reject(new Error('down')) });
    await open(h.api, 'Satellites');
    expect(screen.queryByRole('combobox', { name: 'Pipeline of entry 1' })).toBeNull();
    expect(screen.getAllByRole('button', { name: 'Try again' }).length).toBe(2);
  });

  it('show the verified frequency with a decimal comma in Brazilian Portuguese', async () => {
    const h = harness();
    await open(h.api, 'Satélites', 'pt-BR');
    expect(screen.getByRole('textbox', { name: 'Frequência da entrada 1' })).toHaveValue('1694,1');
    expect(screen.getByText('Frequência verificada: 1700 MHz.')).toBeInTheDocument();
  });

});

describe('the structured editors of the page', () => {
  it.each(['Network', 'Processing', 'Satellites'])('have no accessibility violation in both themes (%s)', async (section) => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const { unmount } = render(
        <TestProviders>
          <ConfigurationPage api={harness().api} />
        </TestProviders>,
      );
      await settle();
      fireEvent.click(screen.getByRole('button', { name: section }));
      await settle();
      expect(screen.getAllByRole('group').length).toBeGreaterThan(0);
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the network lists', () => {
  it('edit the host names row by row and save the same list', async () => {
    const h = harness();
    await open(h.api, 'Network');
    const hosts = screen.getByRole('group', { name: /Allowed host names/ });
    fireEvent.click(within(hosts).getByRole('button', { name: 'Add an entry' }));
    fireEvent.change(within(hosts).getByRole('textbox', { name: 'Host name 1' }), { target: { value: ' station.local ' } });
    await save();
    expect(h.save.mock.calls[0]?.[1]).toEqual({
      listenAddress: '127.0.0.1',
      port: 8790,
      allowedHosts: ['station.local'],
      https: 'off',
      certificateFile: '',
      privateKeyFile: '',
      httpRedirectPort: 0,
      phoneHttpsPort: 8791,
      trustedProxies: [],
    });
  });
});
