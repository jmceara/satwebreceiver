// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { isConfigSchema } from '../../api/guards';
import type { ConfigDocument, ConfigField, ConfigSchema } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { INTERFACE_MODE_KEY } from '../../shared/interfaceMode';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';
import { editorOf, fromDraft, toDraft } from './fieldModel';
import { playbackMetadata } from './playbackFiles';

beforeEach(() => {
  window.localStorage.clear();
  // These tests exercise the advanced editors; the simple setup has its own tests.
  window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
});

if (!isConfigSchema(schemaSample)) throw new Error('unexpected sample');
/** The metadata the backend serves (`tests/data/api/config-schema.json`, checked by its contract test). */
const PLAYBACK = schemaSample.fields.find((field) => field.key === 'sdr.playbackFiles') as ConfigField;

const STORED = {
  noaa19: { path: 'playback/noaa19.raw', format: 'cs16', sampleRate: 2_048_000, frequencyHz: 137_100_000 },
  meteor: { path: 'playback/meteor.raw', format: 'cu8', sampleRate: 1_024_000, frequencyHz: 137_900_000 },
};

interface Options {
  readonly stored?: Record<string, unknown>;
  readonly field?: ConfigField;
  readonly saved?: Error;
}

function harness(options: Options = {}) {
  const schema: ConfigSchema = { ...schemaSample, sections: ['sdr'], fields: (schemaSample.fields as unknown as ConfigField[]).filter((field) => field.key.startsWith('sdr.')) };
  const document: ConfigDocument = {
    revision: '00ab-1',
    restartPending: [],
    settings: { sdr: { playbackFiles: options.stored ?? {}, devices: {}, remoteSources: [], scanIntervalSeconds: 3, simulatedDevicesEnabled: false, maxConnectedDevices: 4 } },
  };
  const save = vi.fn<ConfigurationApi['saveConfigSection']>(() =>
    options.saved !== undefined
      ? Promise.reject(options.saved)
      : Promise.resolve({ revision: '00ab-2', changedSections: [], restartPending: [], warnings: [] }),
  );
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
    getSdrCapabilities: unused,
    probeSdrDevice: unused,
    testRemoteSource: () => Promise.reject(new Error('the remote sources are not tested by this test')),
    getPlugins: () => Promise.reject(new Error('the plugins are not read by this test')),
    getPlugin: () => Promise.reject(new Error('the plugins are not read by this test')),
    getPipelines: () => Promise.reject(new Error('the pipelines are not read by this test')),
    commandPipeline: () => Promise.reject(new Error('the pipelines are not commanded by this test')),
  };
  return { api, save };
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

describe('the playback files model', () => {
  it('reads the formats and limits from the metadata the server sends', () => {
    expect(editorOf(PLAYBACK)).toBe('playbackFiles');
    const metadata = playbackMetadata(PLAYBACK);
    expect(metadata?.format.values).toEqual(['cu8', 'cs16', 'cf32']);
    expect(metadata?.sampleRate.maximum).toBe(1_000_000_000);
    expect(metadata?.frequencyHz.maximum).toBe(40_000_000_000);
    expect(metadata?.nameMaxLength).toBe(128);
    expect(metadata?.maxItems).toBe(64);
  });

  it('holds one row per file and saves the same object the JSON text did', () => {
    const rows = toDraft(PLAYBACK, STORED);
    expect(rows).toEqual([
      { name: 'noaa19', path: 'playback/noaa19.raw', format: 'cs16', sampleRate: 2_048_000, frequencyHz: 137_100_000 },
      { name: 'meteor', path: 'playback/meteor.raw', format: 'cu8', sampleRate: 1_024_000, frequencyHz: 137_900_000 },
    ]);
    expect(fromDraft(PLAYBACK, rows)).toEqual({ ok: true, value: STORED });
    expect(toDraft(PLAYBACK, undefined)).toEqual([]);
    expect(fromDraft(PLAYBACK, [])).toEqual({ ok: true, value: {} });
  });

  it('refuses a row that is not complete, or a name used twice', () => {
    const row = { name: 'a', path: 'playback/a.raw', format: 'cu8', sampleRate: 1, frequencyHz: 0 };
    expect(fromDraft(PLAYBACK, [{ ...row, name: ' ' }])).toEqual({ ok: false, problems: [{ row: 0, reason: 'missingName' }] });
    // Both rows are marked: neither can keep the name.
    expect(fromDraft(PLAYBACK, [row, row])).toEqual({
      ok: false,
      problems: [
        { row: 0, reason: 'duplicateName' },
        { row: 1, reason: 'duplicateName' },
      ],
    });
    expect(fromDraft(PLAYBACK, [{ ...row, path: '' }])).toEqual({ ok: false, problems: [{ row: 0, reason: 'missingPath' }] });
    expect(fromDraft(PLAYBACK, [{ ...row, sampleRate: null }])).toEqual({ ok: false, problems: [{ row: 0, reason: 'missingRate' }] });
    expect(fromDraft(PLAYBACK, [{ ...row, frequencyHz: null }])).toEqual({ ok: false, problems: [{ row: 0, reason: 'missingFrequency' }] });
  });

  it('is not edited as text when the server sent no entry metadata', () => {
    const { items, ...older } = PLAYBACK;
    expect(items).toBeDefined();
    expect(editorOf(older as ConfigField)).toBe('unavailable');
  });
});

describe('Configuration → SDR (task 328)', () => {
  it('has no receiver, remote source or raw IQ file editor, and links to the SDR Manager', async () => {
    await open({ stored: STORED });
    expect(screen.getByText(/each one has its settings in the SDR Manager/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the SDR Manager' })).toHaveAttribute('href', '/sdr-manager');
    expect(screen.queryByRole('table')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Add a file' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Add a remote receiver' })).toBeNull();
    expect(screen.queryByText('noaa19')).toBeNull();
    // The options that are not about one receiver stay, with the Save of the section.
    expect(screen.getByLabelText(/^Device scan interval/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeInTheDocument();
  });

  it('saves the section with the receivers, the sources and the files exactly as stored', async () => {
    const h = await open({ stored: STORED });
    fireEvent.change(screen.getByLabelText(/^Device scan interval/), { target: { value: '5' } });
    await press('Save');
    const confirm = screen.queryByRole('button', { name: 'Save the change' });
    if (confirm !== null) await press('Save the change');
    const values = h.save.mock.calls.at(-1)?.[1] as Record<string, unknown>;
    expect(values['playbackFiles']).toEqual(STORED);
    expect(values['devices']).toEqual({});
    expect(values['remoteSources']).toEqual([]);
    expect(values['scanIntervalSeconds']).toBe(5);
  });
});

