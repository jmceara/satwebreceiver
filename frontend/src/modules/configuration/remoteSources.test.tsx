// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { ApiClientError } from '../../api/errors';
import { isConfigSchema } from '../../api/guards';
import type { ConfigDocument, ConfigField, ConfigSchema, SdrRemoteTest } from '../../api/types';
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
  readonly saved?: Error;
  readonly test?: () => Promise<SdrRemoteTest>;
}

function harness(options: Options = {}) {
  const schema: ConfigSchema = { ...schemaSample, sections: ['sdr'], fields: [REMOTE] };
  const document: ConfigDocument = {
    revision: '00ab-1',
    restartPending: [],
    settings: { sdr: { remoteSources: options.stored ?? [] } },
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
    getSdrCapabilities: unused,
    probeSdrDevice: unused,
    testRemoteSource: test,
    getPlugins: unused,
    getPlugin: unused,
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

/** Saves the section; the options that affect the reception ask for a confirmation first. */
async function save() {
  await press('Save');
  const confirm = screen.queryByRole('button', { name: 'Save the change' });
  if (confirm !== null) await press('Save the change');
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

describe('the remote sources editor', () => {
  it('lists the stored sources with their protocol and address, marks the estimate and passes the axe check', async () => {
    await open({ stored: STORED });
    expect(screen.getByText('Shed receiver')).toBeInTheDocument();
    expect(screen.getByText('pi.lan:1234')).toBeInTheDocument();
    expect(screen.getByText('rtl_tcp')).toBeInTheDocument();
    await press('Edit the source Shed receiver');
    expect(screen.getByRole('heading', { name: /^Estimated bandwidth/ })).toBeInTheDocument();
    expect(screen.getByText('Estimate')).toBeInTheDocument();
    expect(screen.getByText(/^About /)).toHaveTextContent('About 32.8 Mbit/s');
    // The protocol's own option only.
    expect(screen.getByRole('switch', { name: /RTL-SDR Blog fork/ })).toBeInTheDocument();
    expect(screen.queryByLabelText(/^Sample format/)).toBeNull();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('adds a source with the defaults of its protocol and saves it', async () => {
    const h = await open();
    expect(screen.getByText('No remote source is configured.')).toBeInTheDocument();
    await press('Add a remote source');
    type('Name', 'Roof Pi');
    type('Identifier', 'roof');
    type('Host', '192.168.1.20');
    await press('Done');
    await save();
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
  });

  it('shows the options of a SpyServer only, moves the default port and estimates per decimation', async () => {
    const h = await open();
    await press('Add a remote source');
    fireEvent.change(screen.getByLabelText(/^Protocol/), { target: { value: 'spyserver' } });
    expect(screen.getByLabelText(/^Port/)).toHaveValue('5555');
    expect(screen.getByLabelText(/^Sample format/)).toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: /RTL-SDR Blog fork/ })).toBeNull();
    fireEvent.change(screen.getByLabelText(/^Decimation/), { target: { value: '4' } });
    fireEvent.change(screen.getByLabelText(/^Sample rate of the receiver/), { target: { value: '2400000' } });
    // 2.4 Msps / 4 as 16-bit: 2.4e6 / 4 * 4 bytes * 8 bits.
    expect(screen.getByText(/^About /)).toHaveTextContent('About 19.2 Mbit/s');
    fireEvent.change(screen.getByLabelText(/^Sample format/), { target: { value: 'cu8' } });
    expect(screen.getByText(/^About /)).toHaveTextContent('About 9.6 Mbit/s');
    type('Name', 'Garden');
    type('Host', 'spy.example.org');
    await press('Done');
    await save();
    const [source] = saved(h) as { protocol: string; port: number; options: Record<string, unknown> }[];
    expect(source?.protocol).toBe('spyserver');
    expect(source?.port).toBe(5555);
    expect(source?.options).toEqual({ 'spyserver.format': 'cu8' });
  });

  it('refuses a row that is not complete before saving, and puts the problems of the server on their control', async () => {
    const problems = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'invalid',
      status: 400,
      errorClass: 'invalid_input',
      fields: [{ field: 'sdr.remoteSources.0.host', code: 'config.invalid_format', message: 'Host refused.' }],
    });
    const h = await open({ stored: STORED, saved: problems });
    await press('Add a remote source');
    await press('Done');
    await save();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getAllByText('Give this source a name.').length).toBeGreaterThan(0);
    await press('Remove the source source-2');
    await press('Remove');
    await save();
    await press('Edit the source Shed receiver');
    expect(screen.getByLabelText(/^Host/)).toHaveAccessibleDescription(/does not have the required format/);
    expect(screen.getByLabelText(/^Host/)).toBeInvalid();
  });

  it('fixes the identifier of a saved source and removes a source after a confirmation', async () => {
    const h = await open({ stored: STORED });
    await press('Edit the source Shed receiver');
    expect(screen.getByLabelText(/^Identifier/)).toHaveAttribute('readonly');
    await press('Done');
    await press('Remove the source Shed receiver');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(/is no longer configured/)).toBeInTheDocument();
    await press('Remove');
    await save();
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

  it('says why a test was not made, and does not offer one for a source that is not saved yet', async () => {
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
    // A source whose connection was edited is not the saved one: the test opens the saved source.
    await press('Edit the source Shed receiver');
    type('Host', 'other.lan');
    await press('Done');
    expect(screen.getByRole('button', { name: 'Test the connection to Shed receiver' })).toBeDisabled();
    expect(h.test).toHaveBeenCalledTimes(1);
  });
});
