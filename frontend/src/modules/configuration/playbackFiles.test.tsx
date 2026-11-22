// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { ApiClientError } from '../../api/errors';
import { isConfigSchema } from '../../api/guards';
import type { ConfigDocument, ConfigField, ConfigSchema } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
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
  const schema: ConfigSchema = { ...schemaSample, sections: ['sdr'], fields: [options.field ?? PLAYBACK] };
  const document: ConfigDocument = {
    revision: '00ab-1',
    restartPending: [],
    settings: { sdr: { playbackFiles: options.stored ?? {} } },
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

/** Types into a control found by the start of its label (a required label ends with a mark). */
const type = (label: string, value: string) => {
  fireEvent.change(screen.getByLabelText(new RegExp(`^${label}`)), { target: { value } });
};

/** Saves the open file dialog (ADR-035: each file is saved from its own dialog). */
async function save() {
  const dialog = screen.getAllByRole('dialog').find((candidate) => within(candidate).queryByRole('button', { name: 'Save' }) !== null);
  if (dialog === undefined) throw new Error('no dialog with a Save button');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await settle();
  await settle();
  const confirm = screen.queryByRole('button', { name: 'Save the change' });
  if (confirm !== null) await press('Save the change');
}

/** The `playbackFiles` value of the last save. */
function saved(h: ReturnType<typeof harness>): unknown {
  return (h.save.mock.calls.at(-1)?.[1] as { playbackFiles: unknown } | undefined)?.playbackFiles;
}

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

describe('the playback files editor', () => {
  it('lists the declared files in a table', async () => {
    await open({ stored: STORED });
    const table = screen.getByRole('table', { name: 'Declared raw IQ files' });
    const rows = within(table).getAllByRole('row');
    expect(rows).toHaveLength(3);
    expect(within(rows[1] as HTMLElement).getByText('noaa19')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('playback/noaa19.raw')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('cs16')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('2,048,000')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('137,100,000')).toBeInTheDocument();
  });

  it('says so when no file is declared, and offers no JSON text', async () => {
    await open();
    expect(screen.getByText('No raw IQ file declared.')).toBeInTheDocument();
    expect(document.querySelector('textarea')).toBeNull();
  });

  it('adds a file by its path and saves the expected JSON', async () => {
    const h = await open();
    await press('Add a file');
    type('Name', 'noaa19');
    type('Path', 'playback/noaa19.raw');
    fireEvent.change(screen.getByLabelText(/^Sample format/), { target: { value: 'cs16' } });
    type('Sample rate', '2048000');
    // The unit is megahertz at first: 137.1 MHz.
    type('Center frequency', '137.1');
    await save();
    expect(saved(h)).toEqual({
      noaa19: { path: 'playback/noaa19.raw', format: 'cs16', sampleRate: 2_048_000, frequencyHz: 137_100_000 },
    });
  });

  it('offers exactly the formats of the metadata', async () => {
    const field: ConfigField = {
      ...PLAYBACK,
      items: {
        key: PLAYBACK.items?.key ?? null,
        value: {
          ...(PLAYBACK.items?.value as NonNullable<ConfigField['items']>['value']),
          options: (PLAYBACK.items?.value.options ?? []).map((option) =>
            option.name === 'format' ? { ...option, item: { ...option.item, values: ['cf32', 'ci8'] } } : option,
          ),
        },
      },
    };
    await open({ field });
    await press('Add a file');
    const options = within(screen.getByLabelText(/^Sample format/)).getAllByRole('option');
    expect(options.map((option) => option.textContent)).toEqual(['cf32', 'ci8']);
  });

  it('converts the center frequency from kilohertz to hertz', async () => {
    const h = await open();
    await press('Add a file');
    type('Name', 'lw');
    type('Path', 'playback/lw.raw');
    type('Sample rate', '48000');
    fireEvent.change(screen.getByLabelText(/^Frequency unit/), { target: { value: 'kHz' } });
    type('Center frequency', '198.5');
    await save();
    expect(saved(h)).toEqual({ lw: { path: 'playback/lw.raw', format: 'cu8', sampleRate: 48_000, frequencyHz: 198_500 } });
  });

  it('refuses a name another file already has, and saves nothing', async () => {
    const h = await open({ stored: STORED });
    await press('Add a file');
    type('Name', 'noaa19');
    expect(screen.getByText('Another file already has this name.')).toBeInTheDocument();
    type('Path', 'playback/other.raw');
    type('Sample rate', '1000');
    type('Center frequency', '100');
    await save();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getAllByText('Another file already has this name.').length).toBeGreaterThan(0);
  });

  it('refuses a file without a sample rate, and says which', async () => {
    const h = await open();
    await press('Add a file');
    type('Name', 'a');
    type('Path', 'playback/a.raw');
    type('Center frequency', '100');
    await save();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getAllByText('Enter the sample rate as a whole number.').length).toBeGreaterThan(0);
  });

  it('edits a file and keeps the others as they were', async () => {
    const h = await open({ stored: STORED });
    await press('Edit the file meteor');
    type('Path', 'playback/meteor-2.raw');
    await save();
    expect(saved(h)).toEqual({ ...STORED, meteor: { ...STORED.meteor, path: 'playback/meteor-2.raw' } });
  });

  it('asks before removing a file', async () => {
    const h = await open({ stored: STORED });
    await press('Remove the file noaa19');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(/The file noaa19 is no longer declared/)).toBeInTheDocument();
    await press('Cancel');
    expect(screen.getByText('noaa19')).toBeInTheDocument();
    await press('Remove the file noaa19');
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    await settle();
    await settle();
    // Removed and saved at once, without the page's Save.
    expect(saved(h)).toEqual({ meteor: STORED.meteor });
    expect(screen.queryByText('noaa19')).not.toBeInTheDocument();
  });

  it('puts each problem of the server on the control that caused it', async () => {
    const problems = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'invalid',
      status: 400,
      errorClass: 'invalid_input',
      fields: [
        { field: 'sdr.playbackFiles.noaa19.sampleRate', code: 'config.out_of_range', message: 'Rate refused.' },
        { field: 'sdr.playbackFiles.noaa19.path', code: 'config.invalid_format', message: 'Path refused.' },
      ],
    });
    await open({ stored: STORED, saved: problems });
    await press('Edit the file noaa19');
    await save();
    // The dialog stays open with the problems on their controls.
    // The message of the server is shown by its code, as everywhere in the Configuration module.
    const rate = screen.getByLabelText(/^Sample rate/);
    const path = screen.getByLabelText(/^Path/);
    expect(rate).toHaveAccessibleDescription(/outside the accepted range/);
    expect(path).toHaveAccessibleDescription(/does not have the required format/);
    expect(rate).toBeInvalid();
    expect(path).toBeInvalid();
    expect(screen.getByLabelText(/^Sample format/)).not.toBeInvalid();
  });

  it('has no accessibility violations, with the form open, in both themes', async () => {
    await open({ stored: STORED });
    await press('Edit the file noaa19');
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset['theme'] = theme;
      expect(await accessibilityViolations(document.body)).toEqual([]);
    }
  });
});
