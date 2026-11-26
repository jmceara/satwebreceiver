// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { ApiClientError } from '../../api/errors';
import { isConfigSchema } from '../../api/guards';
import type { SocketSubscriber } from '../../api/socket';
import type {
  ChannelEvent,
  ConfigDocument,
  ConfigSchema,
  PipelineList,
  PluginDetail,
  SatelliteList,
  SdrCapabilities,
  SdrDevice,
  SdrDeviceList,
} from '../../api/types';
import {
  AIRSPY_CAPABILITIES,
  AIRSPY_DEVICE,
  AIRSPY_ID,
  DRIVERS,
  GOES_18,
  GOES_19,
  GOES_PLUGIN,
  OTHER_SATELLITE,
  RTL_CAPABILITIES,
  RTL_DEVICE,
  RTL_ID,
  SLOW_CAPABILITIES,
  device,
} from '../../test/simpleSetupFixtures';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { ConfigurationPage, type ConfigurationApi } from './ConfigurationPage';
import { INTERFACE_MODE_KEY } from '../../shared/interfaceMode';

if (!isConfigSchema(schemaSample)) throw new Error('unexpected sample');
const SCHEMA: ConfigSchema = schemaSample;

const SINCE = '2026-11-15T12:00:00.000Z';

/** What stands in Configuration → SDR where the receiver editors were (task 328). */
const MOVED = /each one has its settings in the SDR Manager/;

beforeEach(() => {
  window.localStorage.clear();
});

const PLUGIN_DETAIL: PluginDetail = {
  position: 0,
  id: 'goes-hrit',
  name: 'GOES-R HRIT',
  protocol: 'goes-hrit',
  version: '0.1.0',
  state: 'available',
  reasons: [],
  metadata: GOES_PLUGIN,
};

const satelliteList = (): SatelliteList => ({
  revision: 'sat-1',
  profiles: [GOES_19, GOES_18, OTHER_SATELLITE],
  skipped: [],
  ignoredOverrides: [],
  selections: [],
  suggestion: null,
});

interface Options {
  readonly devices?: SdrDevice[];
  readonly capabilities?: Record<string, SdrCapabilities>;
  readonly settings?: Record<string, unknown>;
  readonly instances?: PipelineList['instances'];
  readonly save?: (section: string, values: Record<string, unknown>) => Error | undefined;
  readonly noPlugins?: boolean;
}

/** A socket that keeps the subscribers of each channel, so a test can push an event. */
function fakeSocket() {
  const channels = new Map<string, Set<SocketSubscriber<never>>>();
  // Like the real client, a new subscriber receives the last message of the channel at once.
  const last = new Map<string, ChannelEvent>();
  const subscribe = ((channel: string, _accept: unknown, subscriber: SocketSubscriber<never>) => {
    const set = channels.get(channel) ?? new Set();
    set.add(subscriber);
    channels.set(channel, set);
    const previous = last.get(channel);
    if (previous !== undefined) (subscriber as SocketSubscriber<unknown>).onEvent(previous);
    return () => {
      set.delete(subscriber);
    };
  }) as never;
  const emit = (channel: string, data: unknown) => {
    const event = { channel, seq: 1, time: SINCE, dropped: 0, data } satisfies ChannelEvent;
    last.set(channel, event);
    for (const subscriber of channels.get(channel) ?? []) (subscriber as SocketSubscriber<unknown>).onEvent(event);
  };
  return { socket: { subscribe }, emit };
}

function harness(options: Options = {}) {
  const devices = options.devices ?? [RTL_DEVICE, AIRSPY_DEVICE];
  const list: SdrDeviceList = { revision: 1, lastScan: SINCE, scanIntervalSeconds: 3, devices, drivers: DRIVERS };
  const capabilities = options.capabilities ?? { [RTL_ID]: RTL_CAPABILITIES, [AIRSPY_ID]: AIRSPY_CAPABILITIES };
  const document: ConfigDocument = {
    revision: 'rev-1',
    restartPending: [],
    settings: options.settings ?? {
      sdr: { devices: {}, playbackFiles: {}, maxConnectedDevices: 2 },
      storage: { productsDir: 'products' },
      pipelines: { instances: {} },
    },
  };
  // What the station reports now: the request and the channel tell the same truth.
  let pipelines: PipelineList['instances'] = options.instances ?? [];
  const sockets = fakeSocket();
  const emit = (channel: string, data: unknown) => {
    if (channel === 'pipelines.state') pipelines = (data as PipelineList).instances;
    sockets.emit(channel, data);
  };
  let revision = 1;
  const save = vi.fn<ConfigurationApi['saveConfigSection']>((section, values) => {
    const failure = options.save?.(section, values);
    if (failure !== undefined) return Promise.reject(failure);
    revision += 1;
    return Promise.resolve({ revision: `rev-${String(revision)}`, changedSections: [section], restartPending: [], warnings: [] });
  });
  const command = vi.fn<ConfigurationApi['commandPipeline']>(() => Promise.reject(new Error('unused')));
  const unused = () => Promise.reject(new Error('unused'));
  const api: ConfigurationApi = {
    getConfig: () => Promise.resolve(document),
    getConfigSchema: () => Promise.resolve(SCHEMA),
    getRestartCapability: () => Promise.resolve({ available: false }),
    validateConfigSection: () => Promise.resolve({ valid: true, issues: [] }),
    saveConfigSection: save,
    requestRestart: () => Promise.resolve({ restarting: true }),
    getPlatform: unused,
    getSatellites: () => Promise.resolve(satelliteList()),
    getSdrDevices: () => Promise.resolve(list),
    rescanSdrDevices: unused,
    getSdrCapabilities: (id) =>
      Promise.resolve({
        device: id,
        source: capabilities[id] === undefined ? 'unknown' : 'probed',
        observedAt: SINCE,
        capabilities: capabilities[id] ?? null,
      }),
    probeSdrDevice: (id) =>
      Promise.resolve({ device: id, source: 'probed', observedAt: SINCE, capabilities: capabilities[id] ?? null }),
    testRemoteSource: () => Promise.reject(new Error('the remote sources are not tested by this test')),
    getPlugins: () =>
      Promise.resolve({
        contract: '1.0',
        plugins: options.noPlugins === true ? [] : [{ position: 0, id: 'goes-hrit', name: 'GOES-R HRIT', protocol: 'goes-hrit', version: '0.1.0', state: 'available', reasons: [] }],
      }),
    getPlugin: () => Promise.resolve(PLUGIN_DETAIL),
    getPipelines: () => Promise.resolve({ instances: pipelines }),
    commandPipeline: command,
  };
  return { api, save, command, socket: sockets.socket, emit };
}

const settle = () =>
  act(async () => {
    for (let step = 0; step < 12; step += 1) await Promise.resolve();
  });

const press = async (name: string | RegExp) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};

async function open(options: Options = {}, props: { initialSection?: string; newReception?: boolean } = {}) {
  const h = harness(options);
  render(
    <TestProviders>
      <ConfigurationPage api={h.api} socket={h.socket} {...props} />
    </TestProviders>,
  );
  await settle();
  // The Simple mode opens on Interface; the simple setup is the Reception section.
  if (props.initialSection === undefined) await press('Reception');
  return h;
}

const selectSatellite = async (id: string) => {
  fireEvent.change(screen.getByLabelText('Satellite'), { target: { value: id } });
  await settle();
};

const summary = () => within(document.querySelector('dl.simple-summary') as HTMLElement);

describe('the interface mode on the reception setup', () => {
  it('works without browser storage', async () => {
    const getItem = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    const setItem = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    try {
      await open();
      // SDR is listed in both modes (task 269); its editor is advanced.
      await press('SDR');
      expect(screen.getByText(MOVED)).toBeInTheDocument();
      await press('General');
      fireEvent.click(screen.getByRole('switch', { name: 'Advanced mode' }));
      await settle();
      expect(screen.getByRole('switch', { name: 'Advanced mode' })).toBeChecked();
      await press('SDR');
      expect(screen.getByText(MOVED)).toBeInTheDocument();
    } finally {
      getItem.mockRestore();
      setItem.mockRestore();
    }
  });

  it('opens the simple setup from New reception, and lists SDR and Pipelines in both modes', async () => {
    await open({}, { initialSection: 'pipelines', newReception: true });
    // "New reception" of the Pipeline Manager opens the simple setup.
    expect(screen.getByRole('heading', { name: '1. Receiver' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reception' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'SDR' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Pipelines' })).toBeInTheDocument();
    // The Reception section has no mode switch: the only one is in the Interface section.
    expect(screen.queryByRole('switch', { name: 'Advanced mode' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Advanced' })).toBeNull();
    await press('General');
    fireEvent.click(screen.getByRole('switch', { name: 'Advanced mode' }));
    await settle();
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('advanced');
    expect(screen.getByRole('button', { name: 'SDR' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Pipelines' })).toBeInTheDocument();
    // The Advanced mode shows everything: the simple setup stays listed.
    expect(screen.getByRole('button', { name: 'Reception' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('switch', { name: 'Advanced mode' }));
    await settle();
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('simple');
    expect(screen.getByRole('button', { name: 'SDR' })).toBeInTheDocument();
  });

  it('opens a deep link to SDR in the Simple mode with its options named, and shows the editor in the Advanced mode', async () => {
    await open({}, { initialSection: 'sdr' });
    // The receiver editors moved to Receivers: both modes show the sentence and the link; the Simple mode also says what it hides.
    expect(screen.getByText(MOVED)).toBeInTheDocument();
    expect(screen.getByText(/more options of this section are shown in the Advanced mode/)).toBeInTheDocument();
    expect(screen.queryByText('Advanced screen')).toBeNull();
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBeNull();
    await press('General');
    fireEvent.click(screen.getByRole('switch', { name: 'Advanced mode' }));
    await settle();
    await press('SDR');
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('advanced');
    expect(screen.getByText(MOVED)).toBeInTheDocument();
  });
});

describe('the simple flow', () => {
  it('configures a GOES-19 reception on an RTL-SDR from an empty configuration', async () => {
    const h = await open();
    expect(screen.getByRole('heading', { name: '1. Receiver' })).toBeInTheDocument();
    // The products folder is prefilled with its current value, and nothing is derived yet.
    expect(screen.getByLabelText('Products directory')).toHaveValue('products');
    expect(document.querySelector('dl.simple-summary')).toBeNull();

    await press('Use RTL-SDR Blog V3 as the receiver');
    await selectSatellite('goes-19');
    // The satellite no plugin supports is not offered; the one not transmitting is marked.
    const options = within(screen.getByLabelText('Satellite')).getAllByRole('option').map((option) => option.textContent);
    expect(options).toEqual(['Choose a satellite', 'GOES-19 · Transmitting', 'GOES-18 · Not transmitting']);

    expect(summary().getByText('GOES-R HRIT')).toBeInTheDocument();
    expect(summary().getByText('GOES HRIT reception')).toBeInTheDocument();
    expect(summary().getByText('goes-19-rtlsdr')).toBeInTheDocument();
    expect(summary().getByText('1,694.1 MHz')).toBeInTheDocument();
    expect(summary().getByText('1.854 MS/s')).toBeInTheDocument();
    expect(summary().getByText('25.4 dB, the middle of the range')).toBeInTheDocument();
    expect(summary().getByText(/added to the configuration/)).toBeInTheDocument();
    // The Bias-T is off, with the warning next to the switch.
    expect(screen.getByRole('switch', { name: /Bias-T/ })).not.toBeChecked();
    expect(screen.getByText(/can damage equipment/)).toBeInTheDocument();

    await press('Create the reception');

    // The folder did not change: only the receiver and the reception are saved, each on the last revision.
    expect(h.save.mock.calls.map((call) => [call[0], call[2]])).toEqual([
      ['sdr', 'rev-1'],
      ['pipelines', 'rev-2'],
    ]);
    const devices = (h.save.mock.calls[0]?.[1] as { devices: Record<string, Record<string, unknown>> }).devices;
    expect(Object.keys(devices)).toEqual([RTL_ID]);
    expect(devices[RTL_ID]).toMatchObject({
      connectAtStartup: true,
      biasTee: false,
      settings: { frequencyHz: 1_694_100_000, sampleRate: 1_854_000, format: 'cu8', gain: { mode: 'overall', db: 25.4 } },
    });
    expect((h.save.mock.calls[0]?.[1] as Record<string, unknown>)['maxConnectedDevices']).toBe(2);
    expect(h.save.mock.calls[1]?.[1]).toEqual({
      instances: {
        'goes-19-rtlsdr': {
          plugin: 'goes-hrit',
          pipeline: 'goes-hrit-reception',
          source: { device: RTL_ID },
          satellite: 'goes-19',
          parameters: {},
          autostart: true,
        },
      },
    });

    // The reception is announced, then its state is shown live as the station reports it.
    expect(screen.getByText(/The reception goes-19-rtlsdr was saved/)).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '4. Summary' })).toBeNull();
    const row = screen.getByRole('row', { name: /goes-19-rtlsdr/ });
    expect(within(row).getByText('Not applied yet')).toBeInTheDocument();
    act(() => {
      h.emit('pipelines.state', {
        instances: [
          { name: 'goes-19-rtlsdr', plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: RTL_ID, satellite: 'goes-19', autostart: true, state: { name: 'Initializing', reason: null, since: SINCE }, lastError: null },
        ],
      });
    });
    expect(within(screen.getByRole('row', { name: /goes-19-rtlsdr/ })).getByText('Initializing')).toBeInTheDocument();
    expect(screen.getByText(/State of goes-19-rtlsdr/)).toBeInTheDocument();
    act(() => {
      h.emit('pipelines.state', {
        instances: [
          { name: 'goes-19-rtlsdr', plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: RTL_ID, satellite: 'goes-19', autostart: true, state: { name: 'Running', reason: null, since: SINCE }, lastError: null },
        ],
      });
    });
    expect(within(screen.getByRole('row', { name: /goes-19-rtlsdr/ })).getByText('Running')).toBeInTheDocument();

    // The advanced mode shows the same reception and receiver.
    await press('General');
    fireEvent.click(screen.getByRole('switch', { name: 'Advanced mode' }));
    await settle();
    await press('Pipelines');
    const table = screen.getByRole('table', { name: 'Declared pipeline instances' });
    expect(within(table).getByRole('row', { name: /goes-19-rtlsdr/ })).toBeInTheDocument();
    expect(within(table).getByText('Running')).toBeInTheDocument();
    await press('SDR');
    expect(screen.getByText(MOVED)).toBeInTheDocument();
  });

  it('saves the folder first, derives the Airspy settings and powers the cable only after the warning is confirmed', async () => {
    const h = await open();
    await press('Use Airspy Mini as the receiver');
    await selectSatellite('goes-18');
    // A satellite that is not transmitting is marked, and can still be chosen.
    expect(screen.getByText(/marked "Not transmitting"/)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Products directory'), { target: { value: ' D:\\Products ' } });
    expect(summary().getByText('3 MS/s')).toBeInTheDocument();
    expect(summary().getByText('Preset sensitivity, level 15')).toBeInTheDocument();
    expect(summary().getByText('D:\\Products')).toBeInTheDocument();

    // Turning the Bias-T on asks first; cancelling leaves it off.
    fireEvent.click(screen.getByRole('switch', { name: /Bias-T/ }));
    await settle();
    expect(screen.getByRole('dialog', { name: 'Power the antenna input?' })).toBeInTheDocument();
    await press('Cancel');
    expect(screen.getByRole('switch', { name: /Bias-T/ })).not.toBeChecked();
    fireEvent.click(screen.getByRole('switch', { name: /Bias-T/ }));
    await settle();
    await press('Switch it on');
    expect(screen.getByRole('switch', { name: /Bias-T/ })).toBeChecked();

    await press('Create the reception');
    expect(h.save.mock.calls.map((call) => call[0])).toEqual(['storage', 'sdr', 'pipelines']);
    expect(h.save.mock.calls[0]?.[1]).toEqual({ productsDir: 'D:\\Products' });
    const devices = (h.save.mock.calls[1]?.[1] as { devices: Record<string, Record<string, unknown>> }).devices;
    expect(devices[AIRSPY_ID]).toMatchObject({
      biasTee: true,
      settings: { sampleRate: 3_000_000, format: 'cs16', gain: { mode: 'preset', name: 'sensitivity', index: 15 } },
    });
    expect(Object.keys((h.save.mock.calls[2]?.[1] as { instances: object }).instances)).toEqual(['goes-18-airspy']);
  });

  it('names a second reception of the same satellite and receiver with a suffix', async () => {
    const entry = { connectAtStartup: true, settings: { frequencyHz: 1_694_100_000, sampleRate: 3_000_000, bandwidthHz: null, gain: { mode: 'overall', db: 20 }, agc: null, format: 'cu8', deviceSettings: {} }, biasTee: false };
    const existing = { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { device: RTL_ID }, satellite: 'goes-19', parameters: {}, autostart: true };
    const h = await open({
      settings: {
        sdr: { devices: { [RTL_ID]: entry }, playbackFiles: {} },
        storage: { productsDir: 'products' },
        pipelines: { instances: { 'goes-19-rtlsdr': existing } },
      },
    });
    await press('Use RTL-SDR Blog V3 as the receiver');
    await selectSatellite('goes-19');
    expect(summary().getByText('goes-19-rtlsdr-2')).toBeInTheDocument();
    // The configured receiver is kept as it is: no change of `sdr` is saved.
    expect(summary().getByText(/already configured, its settings are kept/)).toBeInTheDocument();
    await press('Create the reception');
    expect(h.save.mock.calls.map((call) => call[0])).toEqual(['pipelines']);
    expect(Object.keys((h.save.mock.calls[0]?.[1] as { instances: object }).instances)).toEqual(['goes-19-rtlsdr', 'goes-19-rtlsdr-2']);
  });

  it('does not let a receiver whose driver is not built in be chosen, and says which drivers are missing', async () => {
    await open({ devices: [device('soapysdr:sn:7', 'soapysdr', 'HackRF One'), RTL_DEVICE] });
    expect(screen.getByRole('button', { name: 'Use HackRF One as the receiver' })).toBeDisabled();
    expect(screen.getByText(/driver of this receiver is not built into this station/)).toBeInTheDocument();
    expect(screen.getByText('Drivers not built into this station')).toBeInTheDocument();
    expect(screen.getAllByText('Unsupported').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: 'Use RTL-SDR Blog V3 as the receiver' })).toBeEnabled();
  });

  it('does not let a receiver in use be chosen, and names the reception that holds it', async () => {
    const owned: SdrDevice = { ...RTL_DEVICE, availability: { ...RTL_DEVICE.availability, state: 'owned', owner: { pipeline: 'goes-19-rtlsdr' } } };
    await open({ devices: [owned] });
    expect(screen.getByRole('button', { name: 'Use RTL-SDR Blog V3 as the receiver' })).toBeDisabled();
    expect(screen.getByText('This receiver is in use by the reception goes-19-rtlsdr.')).toBeInTheDocument();
  });

  it('refuses a receiver that cannot meet the plugin minimum, with the numbers, and saves nothing', async () => {
    const h = await open({ capabilities: { [RTL_ID]: SLOW_CAPABILITIES } });
    await press('Use RTL-SDR Blog V3 as the receiver');
    await selectSatellite('goes-19');
    expect(screen.getByText('This receiver cannot receive this satellite')).toBeInTheDocument();
    expect(screen.getByText('The receiver reaches at most 1.8 MS/s; the plugin needs at least 1.854 MS/s.')).toBeInTheDocument();
    expect(document.querySelector('dl.simple-summary')).toBeNull();
    expect(screen.getByRole('button', { name: 'Create the reception' })).toBeDisabled();
    expect(h.save).not.toHaveBeenCalled();
    // No Bias-T switch for a receiver that has none the station can control.
    expect(screen.getByText('This receiver has no Bias-T the station can control.')).toBeInTheDocument();
  });

  it('refuses a configured receiver whose stored rate is too low and points to the advanced mode', async () => {
    const slow = { connectAtStartup: false, settings: { frequencyHz: 1_694_100_000, sampleRate: 1_024_000, bandwidthHz: null, gain: { mode: 'overall', db: 20 }, agc: null, format: 'cu8', deviceSettings: {} } };
    await open({ settings: { sdr: { devices: { [RTL_ID]: slow } }, storage: { productsDir: 'products' }, pipelines: { instances: {} } } });
    await press('Use RTL-SDR Blog V3 as the receiver');
    await selectSatellite('goes-19');
    expect(screen.getByText(/configured for 1.024 MS\/s; the plugin needs at least 1.854 MS\/s. Change it in the advanced mode/)).toBeInTheDocument();
  });

  it('shows a problem of the server on the step that caused it and says what was already saved', async () => {
    const h = await open({
      save: (section) =>
        section === 'pipelines'
          ? new ApiClientError({
              kind: 'api',
              code: 'api.invalid_input',
              message: 'invalid',
              status: 422,
              errorClass: 'invalid_input',
              fields: [{ field: 'pipelines.instances.goes-19-rtlsdr.satellite', code: 'config.unknown_reference', message: 'unknown' }],
            })
          : undefined,
    });
    await press('Use RTL-SDR Blog V3 as the receiver');
    await selectSatellite('goes-19');
    await press('Create the reception');
    expect(h.save.mock.calls.map((call) => call[0])).toEqual(['sdr', 'pipelines']);
    expect(screen.getByText(/The folder and the receiver were saved, but the reception was not/)).toBeInTheDocument();
    // The problem is on the satellite step.
    const field = screen.getByLabelText('Satellite');
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(screen.queryByText(/was saved\./)).toBeNull();
  });

  it('puts a refused folder on the folder field and saves nothing else', async () => {
    const h = await open({
      save: (section) =>
        section === 'storage'
          ? new ApiClientError({
              kind: 'api',
              code: 'api.invalid_input',
              message: 'invalid',
              status: 422,
              errorClass: 'invalid_input',
              fields: [{ field: 'storage.productsDir', code: 'config.path_forbidden', message: 'forbidden' }],
            })
          : undefined,
    });
    await press('Use RTL-SDR Blog V3 as the receiver');
    await selectSatellite('goes-19');
    fireEvent.change(screen.getByLabelText('Products directory'), { target: { value: 'C:\\Windows' } });
    await press('Create the reception');
    expect(h.save.mock.calls.map((call) => call[0])).toEqual(['storage']);
    expect(screen.getByLabelText('Products directory')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.queryByText(/The folder and the receiver were saved/)).toBeNull();
  });

  it('says so when no plugin supports a satellite', async () => {
    await open({ noPlugins: true });
    expect(screen.getByText(/No available plugin supports a satellite of the list/)).toBeInTheDocument();
  });
});

describe('the receptions in the simple view', () => {
  const plain = { plugin: 'goes-hrit', pipeline: 'goes-hrit-reception', source: { device: RTL_ID }, satellite: 'goes-19', parameters: {}, autostart: true };
  const tuned = { ...plain, source: { device: AIRSPY_ID }, satellite: 'goes-18', parameters: { demod: { loop_bandwidth: 0.01 } } };
  const played = { ...plain, source: { file: 'goes.raw' } };
  const state = (name: string, kind: 'Running' | 'Stopped') => ({
    name,
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: RTL_ID,
    satellite: 'goes-19',
    autostart: true,
    state: { name: kind, reason: null, since: SINCE },
    lastError: null,
  });
  const settings = {
    sdr: { devices: {}, playbackFiles: {} },
    storage: { productsDir: 'products' },
    pipelines: { instances: { running: plain, idle: plain, 'tuned-by-hand': tuned, 'from-file': played } },
  };
  const instances = [state('running', 'Running'), state('idle', 'Stopped'), state('tuned-by-hand', 'Stopped'), state('from-file', 'Stopped')];

  it('marks the receptions that are configured in the advanced mode, and links to it', async () => {
    await open({ settings, instances });
    const tunedRow = screen.getByRole('row', { name: /tuned-by-hand/ });
    expect(within(tunedRow).getByText('Configured in advanced mode')).toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /from-file/ })).getByText('Configured in advanced mode')).toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /^idle/ })).queryByText('Configured in advanced mode')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Open the reception tuned-by-hand in advanced mode' }));
    await settle();
    // The link opens the advanced editor of the receptions, where it is editable.
    const table = screen.getByRole('table', { name: 'Declared pipeline instances' });
    expect(within(table).getByRole('row', { name: /tuned-by-hand/ })).toBeInTheDocument();
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('advanced');
  });

  it('starts and stops a reception and keeps Start and Stop for the state it is in', async () => {
    const h = await open({ settings, instances });
    h.command.mockImplementation((name) => Promise.resolve({ ...state(name, 'Running'), stages: [], history: [] }));
    const running = screen.getByRole('row', { name: /^running/ });
    expect(within(running).getByRole('button', { name: 'Start the reception running' })).toBeDisabled();
    expect(within(running).getByRole('button', { name: 'Stop the reception running' })).toBeEnabled();
    const idle = screen.getByRole('row', { name: /^idle/ });
    expect(within(idle).getByRole('button', { name: 'Stop the reception idle' })).toBeDisabled();
    fireEvent.click(within(idle).getByRole('button', { name: 'Start the reception idle' }));
    await settle();
    expect(h.command).toHaveBeenCalledWith('idle', 'start');
    fireEvent.click(within(running).getByRole('button', { name: 'Stop the reception running' }));
    await settle();
    expect(h.command).toHaveBeenCalledWith('running', 'stop');
  });

  it('shows the refusal of a command', async () => {
    const h = await open({ settings, instances });
    h.command.mockRejectedValue(
      new ApiClientError({ kind: 'api', code: 'pipeline.source_not_ready', message: 'The source is not connected and configured.', status: 503, errorClass: 'temporarily_unavailable' }),
    );
    fireEvent.click(within(screen.getByRole('row', { name: /^idle/ })).getByRole('button', { name: 'Start the reception idle' }));
    await settle();
    expect(screen.getByText('The source of this instance is not ready. Check the device and try again.')).toBeInTheDocument();
  });

  it('removes a stopped reception after a confirmation and refuses to remove a running one', async () => {
    const h = await open({ settings, instances });
    fireEvent.click(within(screen.getByRole('row', { name: /^running/ })).getByRole('button', { name: 'Remove the reception running' }));
    await settle();
    expect(screen.getByText('The reception running is running or starting. Stop it in the Pipeline Manager, then remove it.')).toBeInTheDocument();
    expect(h.save).not.toHaveBeenCalled();

    fireEvent.click(within(screen.getByRole('row', { name: /^idle/ })).getByRole('button', { name: 'Remove the reception idle' }));
    await settle();
    await press('Remove');
    expect(h.save).toHaveBeenCalledTimes(1);
    const [section, values, revision] = h.save.mock.calls[0] as [string, { instances: Record<string, unknown> }, string];
    expect([section, revision]).toEqual(['pipelines', 'rev-1']);
    expect(Object.keys(values.instances)).toEqual(['running', 'tuned-by-hand', 'from-file']);
    expect(screen.queryByRole('row', { name: /^idle/ })).toBeNull();
  });

  it('says there is no reception yet', async () => {
    await open();
    expect(screen.getByText('No reception yet. Choose a receiver and a satellite above.')).toBeInTheDocument();
  });
});

describe('the texts', () => {
  it('are in Brazilian Portuguese when the interface is', async () => {
    const h = harness();
    render(
      <TestProviders language="pt-BR">
        <ConfigurationPage api={h.api} socket={h.socket} />
      </TestProviders>,
    );
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'Recepção' }));
    await settle();
    expect(screen.getByRole('heading', { name: '1. Receptor' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '3. Pasta dos produtos' })).toBeInTheDocument();
    // The only switch of the mode is in the Interface section, in Portuguese there too.
    expect(screen.queryByRole('switch', { name: 'Modo avançado' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Usar RTL-SDR Blog V3 como receptor' }));
    await settle();
    fireEvent.change(screen.getByLabelText('Satélite'), { target: { value: 'goes-19' } });
    await settle();
    expect(screen.getByRole('heading', { name: '4. Resumo' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Criar a recepção' })).toBeEnabled();
    fireEvent.click(screen.getByRole('button', { name: 'Geral' }));
    await settle();
    expect(screen.getByRole('switch', { name: 'Modo avançado' })).not.toBeChecked();
  });
});

describe('accessibility', () => {
  it('has no violation in both themes, with the summary shown', async () => {
    const h = harness();
    const ui = (
      <TestProviders>
        <ConfigurationPage api={h.api} socket={h.socket} />
      </TestProviders>
    );
    // The first render checks the empty setup; the second checks it with a receiver and a satellite chosen.
    await expectAccessibleInBothThemes(ui);
  });

  it('has no violation in both themes with a receiver and a satellite chosen', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const h = harness();
      const { unmount } = render(
        <TestProviders>
          <ConfigurationPage api={h.api} socket={h.socket} />
        </TestProviders>,
      );
      await settle();
      fireEvent.click(screen.getByRole('button', { name: 'Reception' }));
      await settle();
      fireEvent.click(screen.getByRole('button', { name: 'Use RTL-SDR Blog V3 as the receiver' }));
      await settle();
      fireEvent.change(screen.getByLabelText('Satellite'), { target: { value: 'goes-19' } });
      await settle();
      expect(document.querySelector('dl.simple-summary')).not.toBeNull();
      const { accessibilityViolations } = await import('../../test/axe');
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
