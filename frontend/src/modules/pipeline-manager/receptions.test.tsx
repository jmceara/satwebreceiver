// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { PipelineList, SdrDeviceList } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import {
  pipelineHarness,
  renderPipelineManager,
  savedInstances,
  settle,
  type PipelineHarness,
  type PipelineHarnessOptions,
} from '../../test/pipelineFixtures';
import { DETAILS, DEVICE_ID, DEVICES, device, PLUGINS, running, SATELLITES, STORED } from '../../test/receptionFixtures';

/**
 * The receptions (`pipelines.instances`) declared, edited, duplicated and removed in the Pipeline
 * Manager (task 330; these were the editor tests of Configuration → Pipelines, task 207): the New
 * reception dialog for a new one, the Settings section for an existing one.
 */

const PLAYBACK = { 'goes.raw': { path: 'playback/goes.raw', format: 'cs16', sampleRate: 2_400_000, frequencyHz: 1_694_100_000 } };

interface Options {
  readonly stored?: Record<string, unknown>;
  readonly instances?: PipelineList['instances'];
  readonly saveError?: Error;
  readonly devices?: SdrDeviceList;
  readonly path?: string;
  readonly more?: PipelineHarnessOptions;
}

async function open(options: Options = {}): Promise<PipelineHarness> {
  const h = pipelineHarness({
    list: { instances: options.instances ?? [] },
    stored: options.stored ?? {},
    plugins: PLUGINS,
    pluginDetails: DETAILS,
    devices: options.devices ?? DEVICES,
    satellites: SATELLITES,
    playbackFiles: PLAYBACK,
    ...(options.saveError === undefined ? {} : { saveError: options.saveError }),
    detail: (name) => ({ ...running(name, 'Stopped'), stages: [], history: [] }),
    ...options.more,
  });
  await renderPipelineManager(h, options.path === undefined ? {} : { path: options.path });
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

/** Confirms a change that affects the reception, when the station asks. */
async function confirmReception() {
  const confirm = screen.queryByRole('button', { name: 'Save the change' });
  if (confirm !== null) fireEvent.click(confirm);
  await settle();
  await settle();
}

/** Saves the open New reception dialog. */
async function saveDialog() {
  const dialog = screen.getByRole('dialog', { name: 'New reception' });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await settle();
  await settle();
  await confirmReception();
}

/** Saves the Settings section of the chosen reception. */
async function saveSettings() {
  fireEvent.click(within(screen.getByRole('group', { name: 'Save the settings of this item' })).getByRole('button', { name: 'Save' }));
  await settle();
  await settle();
  await confirmReception();
}

function openGroups() {
  for (const toggle of document.querySelectorAll<HTMLButtonElement>('.detail-group-toggle[aria-expanded="false"]')) fireEvent.click(toggle);
}

const header = () => document.querySelector('.collection-item-header') as HTMLElement;

describe('the receptions in the Pipeline Manager', () => {
  it('lists the declared instances with their source, satellite and state', async () => {
    await open({ stored: STORED, instances: [running('main', 'Running')] });
    const rows = [...document.querySelectorAll('.collection-row')];
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent('main');
    expect(rows[0]).toHaveTextContent('goes-hrit / goes-hrit-reception');
    expect(rows[0]).toHaveTextContent('Running');
    expect(document.querySelector('.detail-body')).toHaveTextContent(DEVICE_ID);
    // An instance not read by the station yet says so; nothing is shown as running.
    expect(rows[1]).toHaveTextContent('replay');
    expect(rows[1]).toHaveTextContent('Not applied yet');
    fireEvent.click(rows[1] as HTMLElement);
    await settle();
    expect(document.querySelector('.detail-body')).toHaveTextContent('file:sn:goes.raw');
    expect(within(header()).queryByRole('button', { name: 'Start' })).toBeNull();
  });

  it('marks a running reception whose saved configuration waits for a restart (task 232)', async () => {
    await open({
      stored: STORED,
      instances: [{ ...running('main', 'Running'), restartNeeded: true }, { ...running('replay', 'Stopped'), restartNeeded: false }],
    });
    expect(screen.getByText('Restart needed', { selector: '.alert-title' })).toBeInTheDocument();
    fireEvent.click([...document.querySelectorAll('.collection-row')][1] as HTMLElement);
    await settle();
    expect(screen.queryByText('Restart needed', { selector: '.alert-title' })).toBeNull();
  });

  it('says that a saved reception applies at once, not after a restart of the station (task 232)', async () => {
    await open();
    await press('New reception');
    expect(screen.getByText(/A saved reception applies at once, without restarting the station/)).toBeInTheDocument();
    expect(screen.queryByText(/after the next restart/)).toBeNull();
    expect(screen.queryByText(/read when the station starts/i)).toBeNull();
  });

  it('says so when no reception is declared, and offers no text input for code', async () => {
    await open();
    expect(screen.getByText('No pipeline instance is configured')).toBeInTheDocument();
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
    await press('New reception');
    await choose('Plugin', 'goes-hrit');
    await choose('Pipeline', 'goes-hrit-reception');
    const sources = within(screen.getByLabelText(/^Source/)).getAllByRole('option').map((o) => o.textContent);
    expect(sources).toContain('Shed receiver · remote rtl_tcp pi.lan:1234 · reconnecting');
    await choose('Source', 'device:rtltcp:net:shed');
    expect(screen.getByLabelText(/^Source/)).toHaveValue('device:rtltcp:net:shed');
  });

  it('creates a GOES HRIT reception from lists, without typing JSON, and saves the expected shape', async () => {
    const h = await open();
    await press('New reception');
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
    await saveDialog();
    expect(h.save).toHaveBeenCalledTimes(1);
    expect(savedInstances(h)).toEqual({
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
    await press('New reception');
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
    await saveDialog();
    expect(savedInstances(h)).toMatchObject({
      pass: { source: { device: DEVICE_ID }, passGate: { startMarginSeconds: 60, stopMarginSeconds: 60, recordIq: true } },
    });
  });

  it('refuses to record the IQ of a pass from a raw IQ file in the Settings', async () => {
    const h = await open({ stored: { replay: STORED.replay }, path: '/pipeline-manager/replay/settings' });
    openGroups();
    fireEvent.change(screen.getByLabelText('Start'), { target: { value: 'passes' } });
    openGroups();
    fireEvent.click(screen.getByRole('switch', { name: /Record the IQ of each pass/ }));
    await saveSettings();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getByText('The IQ of a pass can be recorded only from a receiver, not from a raw IQ file.')).toBeInTheDocument();
  });

  it('creates a reception fed by a playback file', async () => {
    const h = await open();
    await press('New reception');
    type('Name', 'replay');
    await choose('Plugin', 'goes-hrit');
    await choose('Pipeline', 'goes-hrit-reception');
    await choose('Source', 'file:goes.raw');
    await saveDialog();
    expect(savedInstances(h)).toEqual({
      replay: { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { file: 'goes.raw' }, satellite: null, parameters: {}, autostart: false },
    });
  });

  it('takes the first pipeline of another plugin, and drops the satellite and parameters that no longer apply', async () => {
    const h = await open({ stored: STORED, path: '/pipeline-manager/main/settings' });
    openGroups();
    expect(screen.getByLabelText('Satellite')).toHaveValue('goes-18');
    expect(screen.getByLabelText('symbol_rate')).toHaveValue('1000000');
    fireEvent.change(screen.getByLabelText('Plugin'), { target: { value: 'other' } });
    await saveSettings();
    expect(savedInstances(h)?.['main']).toEqual({
      plugin: 'other',
      pipeline: 'other-chain',
      source: { device: DEVICE_ID },
      satellite: null,
      parameters: {},
      autostart: true,
    });
  });

  it('shows a name the server refuses on the Name control', async () => {
    const refusedName = new ApiClientError({
      kind: 'api',
      code: 'config.invalid',
      message: 'invalid',
      status: 400,
      errorClass: 'invalid_input',
      fields: [{ field: 'pipelines.instances.TestStation', code: 'config.invalid_format', message: 'Name refused.' }],
    });
    await open({ saveError: refusedName });
    await press('New reception');
    type('Name', 'TestStation');
    await choose('Plugin', 'goes-hrit');
    await choose('Pipeline', 'goes-hrit-reception');
    await choose('Source', `device:${DEVICE_ID}`);
    await saveDialog();
    // The dialog stays open with the problem on its control.
    const name = screen.getByLabelText(/^Name/);
    expect(name).toBeInvalid();
    expect(name).toHaveAccessibleDescription(/does not have the required format/);
  });

  it('offers a plugin that cannot run, marked and not selectable', async () => {
    await open();
    await press('New reception');
    const broken = within(screen.getByLabelText(/^Plugin/)).getByRole('option', { name: 'Broken plugin (error)' });
    expect(broken).toBeDisabled();
  });

  it('checks each parameter against its descriptor and refuses to save a bad one', async () => {
    const h = await open({ stored: STORED, path: '/pipeline-manager/main/settings' });
    openGroups();
    const rate = () => screen.getByLabelText('symbol_rate');
    fireEvent.change(rate(), { target: { value: '5' } });
    expect(screen.getByText('Enter a value from 1,000 to 2,000,000.')).toBeInTheDocument();
    expect(rate()).toBeInvalid();
    const save = within(screen.getByRole('group', { name: 'Save the settings of this item' })).getByRole('button', { name: 'Save' });
    expect(save).toBeDisabled();
    fireEvent.change(rate(), { target: { value: '927000' } });
    expect(save).toBeEnabled();
    expect(h.save).not.toHaveBeenCalled();
  });

  it('stores no value for a parameter put back at its default', async () => {
    const h = await open({ stored: STORED, path: '/pipeline-manager/main/settings' });
    openGroups();
    expect(screen.getByLabelText('symbol_rate').closest('.detail-setting')).toHaveTextContent('Default: 927,000.');
    fireEvent.change(screen.getByLabelText('symbol_rate'), { target: { value: '927000' } });
    await saveSettings();
    expect((savedInstances(h) as typeof STORED).main.parameters).toEqual({});
  });

  it('says when the parameters of a stage are not known, and changes none', async () => {
    const stored = { x: { plugin: 'other', pipeline: 'other-chain', source: { file: 'goes.raw' }, satellite: null, parameters: { mystery: { k: 1 } }, autostart: false } };
    const h = await open({ stored, path: '/pipeline-manager/x/settings' });
    expect(screen.getByText(/The parameters of stage mystery are not known/u)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Start'), { target: { value: 'station' } });
    await saveSettings();
    // What the file had stays as it was.
    expect((savedInstances(h) as Record<string, { parameters: unknown }>)['x']?.parameters).toEqual({ mystery: { k: 1 } });
  });

  it('refuses to remove a running reception and says why', async () => {
    await open({ stored: STORED, instances: [running('main', 'Running'), running('replay', 'Stopped')] });
    await press('Remove');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByText(/The reception main is running or starting/)).toBeInTheDocument();
  });

  it('asks before removing a stopped reception', async () => {
    const h = await open({ stored: STORED, instances: [running('main', 'Running'), running('replay', 'Stopped')], path: '/pipeline-manager/replay' });
    await press('Remove');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(/The reception replay is no longer declared/)).toBeInTheDocument();
    expect(within(dialog).getByText(/disappears from the Pipeline Manager/)).toBeInTheDocument();
    await press('Cancel');
    expect(h.save).not.toHaveBeenCalled();
    await press('Remove');
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    await settle();
    await confirmReception();
    // Removed and saved at once.
    expect(savedInstances(h)).toEqual({ main: STORED.main });
  });

  it('duplicates a reception under a new name, not starting by itself', async () => {
    const h = await open({ stored: STORED });
    await press('Duplicate');
    expect(screen.getByLabelText(/^Name/)).toHaveValue('main-copy');
    expect(screen.getByRole('switch', { name: /Start with the application/ })).not.toBeChecked();
    await saveDialog();
    expect(savedInstances(h)).toEqual({ ...STORED, 'main-copy': { ...STORED.main, autostart: false } });
  });

  it('opens the form of a new reception on arrival when asked to', async () => {
    await open({ path: '/pipeline-manager?new=reception' });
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
    await open({ stored: STORED, saveError: problems, path: '/pipeline-manager/main/settings' });
    fireEvent.change(screen.getByLabelText('Start'), { target: { value: 'manual' } });
    await saveSettings();
    // The section stays with the problems on their controls.
    expect(screen.getByLabelText('Receiver')).toBeInvalid();
    expect(screen.getByLabelText('Plugin')).toBeInvalid();
    expect(screen.getByLabelText('Satellite')).not.toBeInvalid();
  });

  it('shows the error state, never an empty list that looks valid, when a list cannot be read', async () => {
    const h = pipelineHarness({ list: { instances: [] } });
    h.services.api.getPlugins = () => Promise.reject(new Error('no plugins'));
    await renderPipelineManager(h);
    expect(screen.queryByRole('button', { name: 'New reception' })).toBeNull();
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
  });

  it('has no accessibility violations, with the dialog open, in both themes', async () => {
    await open({ stored: STORED, instances: [running('main', 'Running')] });
    await press('New reception');
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset['theme'] = theme;
      expect(await accessibilityViolations(document.body)).toEqual([]);
    }
    delete document.documentElement.dataset['theme'];
  });
});
