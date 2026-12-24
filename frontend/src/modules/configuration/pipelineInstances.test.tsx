// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import pluginSample from '../../../../tests/data/api/plugin-detail.json';
import { isConfigSchema, isPluginDetail } from '../../api/guards';
import type {
  ConfigDocument,
  ConfigField,
  ConfigSchema,
  PipelineList,
  PluginParameter,
  PluginSummary,
  SdrDeviceList,
} from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { DETAILS, DEVICE_ID, DEVICES, GOES_PIPELINE, PLUGINS, running, SATELLITES, STORED } from '../../test/receptionFixtures';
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

describe('Configuration and the receptions (task 330, owner correction 2026-12-24)', () => {
  it('has no Pipelines section: a link to it opens the first section, with no sentence that points elsewhere', async () => {
    await open({ stored: STORED, instances: [running('main', 'Running')] });
    const nav = screen.getByRole('navigation', { name: 'Configuration sections' });
    expect(within(nav).queryByRole('button', { name: 'Pipelines' })).toBeNull();
    expect(screen.queryByText(/not edited here any more/u)).toBeNull();
    expect(screen.queryByRole('link', { name: 'Open the Pipeline Manager' })).toBeNull();
    expect(screen.queryByRole('table')).toBeNull();
    expect(screen.queryByRole('button', { name: /reception/iu })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
  });

  it('has no accessibility violations in both themes', async () => {
    await open({ stored: STORED });
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset['theme'] = theme;
      expect(await accessibilityViolations(document.body)).toEqual([]);
    }
    delete document.documentElement.dataset['theme'];
  });
});
