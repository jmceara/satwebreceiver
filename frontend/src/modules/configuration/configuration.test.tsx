// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isConfigDocument, isConfigSaved, isConfigSchema, isConfigValidation } from '../../api/guards';
import type { ConfigDocument, ConfigField, ConfigSaved, ConfigSchema, ConfigValidation } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';
import { fromDraft, sameValue, toDraft } from './fieldModel';
import { issueMessage } from './issueMessage';

// The language chosen in one test is kept in the browser: start every test without one.
beforeEach(() => {
  window.localStorage.clear();
});

const SECTIONS = ['general', 'network', 'interface', 'security', 'sdr', 'satellites', 'antenna', 'pipelines', 'processing', 'storage', 'images', 'monitoring', 'plugins'];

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

const FIELDS: ConfigField[] = [
  field('general.dataDir', { type: 'path' }, { default: 'data' }),
  field('general.logLevel', { type: 'enumeration', values: ['error', 'warning', 'information', 'debug', 'trace'] }, { default: 'information' }),
  field('interface.language', { type: 'enumeration', values: ['en', 'pt-BR'] }, { default: 'en', restartRequired: false }),
  field('network.listenAddress', { type: 'ipAddress' }, { default: '127.0.0.1' }),
  field('network.port', { type: 'integer' }, { default: 8790, minimum: 1, maximum: 65535 }),
  field('network.allowUnauthenticatedRemote', { type: 'boolean' }, { default: false }),
  field('network.allowedClientNetworks', { type: 'networkList' }, { default: ['127.0.0.0/8'] }),
  field('processing.profileOverrides', { type: 'profileOverrides' }, { default: {}, affectsReception: true }),
];

const SCHEMA: ConfigSchema = { schemaVersion: 1, sections: SECTIONS, fields: FIELDS };

function document(language = 'en'): ConfigDocument {
  return {
    revision: '00ab-1',
    restartPending: [],
    settings: {
      general: { dataDir: 'data', logLevel: 'information' },
      interface: { language },
      network: { listenAddress: '127.0.0.1', port: 8790, allowUnauthenticatedRemote: false, allowedClientNetworks: ['127.0.0.0/8', '::1/128'] },
      processing: { profileOverrides: { fftMaxSize: 4096 } },
    },
  };
}

interface Harness {
  readonly api: ConfigurationApi;
  readonly save: ReturnType<typeof vi.fn<ConfigurationApi['saveConfigSection']>>;
  readonly validate: ReturnType<typeof vi.fn<ConfigurationApi['validateConfigSection']>>;
  readonly restart: ReturnType<typeof vi.fn<ConfigurationApi['requestRestart']>>;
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
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(document(options.language)),
    getConfigSchema: () => Promise.resolve(SCHEMA),
    getRestartCapability: () => Promise.resolve({ available: options.restartAvailable ?? false }),
    validateConfigSection: validate,
    saveConfigSection: save,
    requestRestart: restart,
  };
  return { api, save, validate, restart };
}

const settle = () => act(async () => { await Promise.resolve(); await Promise.resolve(); });

async function open(h: Harness, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <ConfigurationPage api={h.api} />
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

  it('shows each kind of value as the text or flag of its control', () => {
    expect(toDraft(byKey('network.port'), 8790)).toBe('8790');
    expect(toDraft(byKey('network.allowUnauthenticatedRemote'), true)).toBe(true);
    expect(toDraft(byKey('network.allowedClientNetworks'), ['a', 'b'])).toBe('a\nb');
    expect(toDraft(byKey('processing.profileOverrides'), { fftMaxSize: 4096, mergePipelineSegments: true })).toBe('fftMaxSize=4096\nmergePipelineSegments=true');
    expect(toDraft(byKey('general.dataDir'), undefined)).toBe('');
  });

  it('reads the text back and only refuses what is not a whole number or a name=value line', () => {
    expect(fromDraft(byKey('network.port'), ' 9001 ')).toEqual({ ok: true, value: 9001 });
    expect(fromDraft(byKey('network.port'), '90.5')).toEqual({ ok: false, reason: 'notInteger' });
    expect(fromDraft(byKey('network.port'), '')).toEqual({ ok: false, reason: 'notInteger' });
    expect(fromDraft(byKey('network.allowedClientNetworks'), 'a\n\n b \r\nc')).toEqual({ ok: true, value: ['a', 'b', 'c'] });
    expect(fromDraft(byKey('processing.profileOverrides'), 'x=1\ny=false')).toEqual({ ok: true, value: { x: 1, y: false } });
    expect(fromDraft(byKey('processing.profileOverrides'), 'x')).toEqual({ ok: false, reason: 'badOverride' });
    expect(fromDraft(byKey('processing.profileOverrides'), 'x=high')).toEqual({ ok: false, reason: 'badOverride' });
    expect(fromDraft(byKey('general.dataDir'), ' /srv/data ')).toEqual({ ok: true, value: '/srv/data' });
    expect(fromDraft(byKey('network.allowUnauthenticatedRemote'), false)).toEqual({ ok: true, value: false });
  });

  it('edits the SDR device entries as a JSON object', () => {
    const devices = field('sdr.devices', { type: 'sdrDevices' }, { default: {}, restartRequired: false });
    const entries = { 'airspy:sn:A1': { connectAtStartup: true } };
    expect(toDraft(devices, entries)).toBe(JSON.stringify(entries, null, 2));
    expect(toDraft(devices, undefined)).toBe('{}');
    expect(fromDraft(devices, JSON.stringify(entries))).toEqual({ ok: true, value: entries });
    expect(fromDraft(devices, '  ')).toEqual({ ok: true, value: {} });
    expect(fromDraft(devices, '[1]')).toEqual({ ok: false, reason: 'badJson' });
    expect(fromDraft(devices, '{"a":')).toEqual({ ok: false, reason: 'badJson' });
  });

  it('edits the raw playback files as a JSON object', () => {
    const files = field('sdr.playbackFiles', { type: 'sdrPlaybackFiles' }, { default: {}, restartRequired: true });
    const entries = { 'a.raw': { path: 'playback/a.raw', format: 'cs16', sampleRate: 2048000, frequencyHz: 137100000 } };
    expect(toDraft(files, entries)).toBe(JSON.stringify(entries, null, 2));
    expect(toDraft(files, undefined)).toBe('{}');
    expect(fromDraft(files, JSON.stringify(entries))).toEqual({ ok: true, value: entries });
    expect(fromDraft(files, '[1]')).toEqual({ ok: false, reason: 'badJson' });
  });

  it('edits the pipeline instances as a JSON object', () => {
    const instances = field('pipelines.instances', { type: 'pipelineInstances' }, { default: {}, restartRequired: true });
    const entries = { main: { plugin: 'catalog', pipeline: 'catalog-chain', source: { file: 'a.raw' }, autostart: true } };
    expect(toDraft(instances, entries)).toBe(JSON.stringify(entries, null, 2));
    expect(toDraft(instances, undefined)).toBe('{}');
    expect(fromDraft(instances, JSON.stringify(entries))).toEqual({ ok: true, value: entries });
    expect(fromDraft(instances, '[1]')).toEqual({ ok: false, reason: 'badJson' });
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
  it('lists the thirteen sections and shows Not Implemented for those without options', async () => {
    await open(harness());
    const nav = screen.getByRole('navigation', { name: 'Configuration sections' });
    expect(within(nav).getAllByRole('button')).toHaveLength(13);
    await go('SDR');
    expect(screen.getByText('Not Implemented')).toBeInTheDocument();
    expect(screen.getByText('This section has no editable option in this version.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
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
    expect(screen.getByRole('switch')).not.toBeChecked();
    expect(screen.getByRole('textbox', { name: /Allowed client networks/ })).toHaveValue('127.0.0.0/8\n::1/128');
    expect(screen.getAllByText('Needs a restart').length).toBeGreaterThan(0);
    await go('Processing');
    expect(screen.getByText('Affects the reception')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /Performance profile overrides/ })).toHaveValue('fftMaxSize=4096');
    await go('Interface');
    expect(screen.queryByText('Needs a restart')).toBeNull();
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
    expect(values).toEqual({ listenAddress: '127.0.0.1', port: 9001, allowUnauthenticatedRemote: false, allowedClientNetworks: ['127.0.0.0/8', '::1/128'] });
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
          { path: 'network.allowedClientNetworks[1]', code: 'config.invalid_format', params: {}, severity: 'error' },
        ],
      },
    });
    await open(h);
    await go('Network');
    await press('Save');
    expect(screen.getByText(/The number is outside the accepted range/)).toBeInTheDocument();
    expect(screen.getByText('The value does not have the required format.')).toBeInTheDocument();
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
    fireEvent.change(screen.getByRole('textbox', { name: /Performance profile overrides/ }), { target: { value: 'fftMaxSize=2048' } });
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
        <ConfigurationPage api={h.api} />
      </TestProviders>,
    );
  });
});
