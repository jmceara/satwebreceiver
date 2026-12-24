// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import capabilitiesSample from '../../../../tests/data/api/sdr-capabilities.json';
import schemaSample from '../../../../tests/data/api/config-schema.json';
import { ApiClientError } from '../../api/errors';
import type { SocketSubscriber } from '../../api/socket';
import { isConfigSchema } from '../../api/guards';
import type {
  ConfigDocument,
  ConfigSchema,
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrDevice,
  SdrDeviceList,
  SdrDeviceStatus,
  SdrRemoteTest,
  SdrRescan,
  SdrSettingsRequest,
  SdrStatusChanged,
} from '../../api/types';
import { PermissionsProvider } from '../../app/permissions';
import { accessibilityViolations } from '../../test/axe';
import { createTranslator } from '../../i18n/translate';
import { renderCollectionScreen } from '../../test/collection';
import { rowsFromJson as remotesFromJson } from '../configuration/remoteSources';
import { playbackMetadata } from '../configuration/playbackFiles';
import type { LayoutStyle } from '../../shared/layoutStyle';
import { applyPlaybackChanges, playbackSettingsGroups } from './playbackSettings';
import { receiverSettingsGroups } from './receiverSettings';
import { SdrManagerPage } from './SdrManagerPage';
import type { SdrManagerServices } from './services';

if (!isConfigSchema(schemaSample)) throw new Error('unexpected sample');
/** The SDR section of the recorded schema: the receiver settings are kept in `sdr.devices` and `sdr.remoteSources`. */
const SAMPLE = schemaSample as unknown as ConfigSchema;
const SCHEMA: ConfigSchema = { ...SAMPLE, fields: SAMPLE.fields.filter((field) => field.key.startsWith('sdr.')) };

const DEVICE_ID = 'simulated:sn:demo';
/** The capabilities the simulated driver reports (recorded body of `GET …/capabilities`). */
const SIMULATED = capabilitiesSample as unknown as SdrCapabilitiesAnswer;

/**
 * A receiver that reports no bandwidth, no AGC, no overall gain, no Bias-T and no sensor. Synthetic:
 * it stands for the smallest capabilities a driver may report, not for a model; no recording of a
 * real receiver exists in this repository (the hardware campaign, task 045, makes them).
 */
const BARE: SdrCapabilitiesAnswer = {
  device: 'synthetic:bare',
  source: 'live',
  observedAt: '2026-11-15T12:00:00.000Z',
  capabilities: {
    revision: 1,
    frequencies: { kind: 'ranges', ranges: [{ min: 24_000_000, max: 1_766_000_000, step: null }] },
    sampleRates: { kind: 'list', values: [1_024_000, 2_048_000, 2_400_000] },
    bandwidths: null,
    gain: { stages: [], overall: null, presets: [] },
    agcModes: [],
    biasTee: { supported: false, readback: null, voltageMv: null, maxCurrentMa: null, limitations: [] },
    temperatureSensor: false,
    formats: [{ format: 'cu8', resolutionBits: 8 }],
    streamingChanges: { frequency: true, sampleRate: false, bandwidth: false, gain: false, agc: false, biasTee: false },
    deviceSettings: [],
  },
};

function device(extra: Partial<SdrDevice> = {}): SdrDevice {
  return {
    id: DEVICE_ID,
    driver: 'simulated',
    manufacturer: 'SatWebReceiver',
    model: 'Simulated receiver',
    serial: '****demo',
    firmware: null,
    simulated: true,
    stableIdentifier: true,
    detected: true,
    configured: true,
    availability: { state: 'owned', lifecycle: 'connected', standardState: 'Available', reason: null, owner: null },
    capabilities: 'live',
    ...extra,
  };
}

const CLOSED = device({
  availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
});

function listOf(...devices: SdrDevice[]): SdrDeviceList {
  return { revision: 1, lastScan: '2026-11-15T12:00:00.000Z', scanIntervalSeconds: 3, devices, drivers: [] };
}

function status(extra: Partial<SdrDeviceStatus> = {}): SdrDeviceStatus {
  return {
    device: DEVICE_ID,
    state: { lifecycle: 'connected', standardState: 'Available', reason: null },
    settings: {
      frequencyHz: 137_500_000,
      sampleRateSps: 2_400_000,
      bandwidthHz: 200_000,
      gain: { overallDb: 20 },
      agc: { mode: null },
    },
    biasTee: { support: 'supported', enabled: false, provenance: 'read_back', storedChoice: false },
    temperature: { supported: true, valueC: 41.5 },
    sampleLoss: [{ origin: 'detectedByDriver', events: 2, samples: 4096 }],
    lastError: null,
    ...extra,
  };
}

interface Harness {
  readonly services: SdrManagerServices;
  readonly api: {
    [K in keyof SdrManagerServices['api']]: ReturnType<typeof vi.fn>;
  };
  readonly channels: Map<string, SocketSubscriber<never>>;
}

interface HarnessOptions {
  readonly list?: SdrDeviceList;
  readonly status?: SdrDeviceStatus;
  readonly capabilities?: SdrCapabilitiesAnswer;
  /** `sdr.devices` and `sdr.remoteSources` as stored. */
  readonly devices?: Record<string, unknown>;
  readonly remoteSources?: readonly Record<string, unknown>[];
  /** `sdr.playbackFiles` as stored. */
  readonly playbackFiles?: Record<string, unknown>;
  /** `pipelines.instances` as stored. */
  readonly instances?: Record<string, unknown>;
}

function harness(options: HarnessOptions = {}): Harness {
  const current = { status: options.status ?? status() };
  const document: ConfigDocument = {
    revision: 'r1',
    restartPending: [],
    settings: {
      sdr: { devices: options.devices ?? {}, remoteSources: options.remoteSources ?? [], playbackFiles: options.playbackFiles ?? {} },
      pipelines: { instances: options.instances ?? {} },
    },
  };
  const api = {
    getConfig: vi.fn(() => Promise.resolve(document)),
    getConfigSchema: vi.fn(() => Promise.resolve(SCHEMA)),
    validateConfigSection: vi.fn(() => Promise.resolve({ valid: true, issues: [] })),
    saveConfigSection: vi.fn(() => Promise.resolve({ revision: 'r2', changedSections: ['sdr'], restartPending: [], warnings: [] })),
    testRemoteSource: vi.fn(),
    getPlugins: vi.fn(() => Promise.resolve({ contract: '1.0', plugins: [] })),
    getPlugin: vi.fn(),
    getSdrDevices: vi.fn(() => Promise.resolve(options.list ?? listOf(device()))),
    rescanSdrDevices: vi.fn(),
    getSdrCapabilities: vi.fn(() => Promise.resolve(options.capabilities ?? SIMULATED)),
    probeSdrDevice: vi.fn(() => Promise.resolve(options.capabilities ?? SIMULATED)),
    getSdrDeviceStatus: vi.fn(() => Promise.resolve(current.status)),
    connectSdrDevice: vi.fn(() => Promise.resolve(status())),
    disconnectSdrDevice: vi.fn(() => Promise.resolve(status({ settings: null }))),
    changeSdrSettings: vi.fn((_id: string, change: SdrSettingsRequest) => {
      const base = current.status;
      const next: SdrDeviceStatus = {
        ...base,
        settings: {
          frequencyHz: change.frequencyHz ?? base.settings?.frequencyHz ?? 137_500_000,
          sampleRateSps: change.sampleRateSps ?? base.settings?.sampleRateSps ?? 2_400_000,
          bandwidthHz: base.settings?.bandwidthHz ?? null,
          ...(change.gain === undefined ? {} : { gain: change.gain as never }),
        },
        ...(change.biasTee === undefined
          ? {}
          : { biasTee: { support: 'supported' as const, enabled: change.biasTee, provenance: 'read_back', storedChoice: change.biasTee } }),
      };
      current.status = next;
      return Promise.resolve(next);
    }),
  };
  const channels = new Map<string, SocketSubscriber<never>>();
  const services: SdrManagerServices = {
    api: api,
    socket: {
      subscribe: ((channel: string, _accept: unknown, subscriber: SocketSubscriber<never>) => {
        channels.set(channel, subscriber);
        return () => {
          channels.delete(channel);
        };
      }),
    },
  };
  return { services, api: api, channels };
}

function renderPage(
  h: Harness,
  options: { language?: 'en' | 'pt-BR'; path?: string; style?: LayoutStyle; mode?: 'simple' | 'advanced' } = {},
) {
  // The SDR Manager is an Advanced screen: it is rendered in that mode unless a test says otherwise.
  return renderCollectionScreen(<SdrManagerPage services={h.services} />, 'sdr-manager', { mode: 'advanced', ...options });
}

/** Opens a section of the chosen receiver (the first one, or the one the address names). */
async function openSection(user: ReturnType<typeof userEvent.setup>, label: string) {
  await user.click(await screen.findByRole('tab', { name: label }));
}

/** The section shown now. */
function shown(): HTMLElement {
  return document.querySelector('.detail-body') as HTMLElement;
}

const refusal = (code: string, message: string) =>
  new ApiClientError({ kind: 'api', code, message, status: 409, errorClass: 'conflict', requestId: 'r' });

describe('SDR Manager: the list and the detail', () => {
  it('lists the devices with their facts, and shows the status and the capabilities of the chosen one', async () => {
    const user = userEvent.setup();
    renderPage(harness());
    expect((await screen.findAllByText('Simulated receiver')).length).toBeGreaterThan(0);
    expect(screen.getAllByText('Simulated').length).toBeGreaterThan(0);
    // The Overview: the masked serial, the live values.
    expect(await within(shown()).findByText('****demo')).toBeInTheDocument();
    const temperature = (await within(shown()).findByText('Temperature')).closest('div') as HTMLElement;
    expect(await within(temperature).findByText('°C')).toBeInTheDocument();
    expect(within(shown()).getByText(/Detected by the driver of the station: 2 events, 4,096 samples/)).toBeInTheDocument();
    await openSection(user, 'Capabilities');
    expect(await within(shown()).findByText(/Read by probing the receiver/)).toBeInTheDocument();
    expect(within(shown()).getByText('auto')).toBeInTheDocument();
  });

  it('shows every feature the receiver lacks as Unsupported and offers no control for it', async () => {
    const user = userEvent.setup();
    const h = harness({ capabilities: BARE, status: status({ biasTee: { support: 'unsupported', enabled: null, provenance: null, storedChoice: null }, temperature: { supported: false, valueC: null }, sampleLoss: null }) });
    renderPage(h);
    // The status says it of the temperature and of the lost samples.
    await waitFor(() => {
      expect(within(shown()).getAllByText('Unsupported')).toHaveLength(2);
    });
    await openSection(user, 'Controls');
    // Bandwidth, gain, AGC and Bias-T: said, never hidden, never simulated.
    await waitFor(() => {
      expect(within(shown()).getAllByText('Unsupported').length).toBeGreaterThanOrEqual(4);
    });
    expect(within(shown()).queryByRole('switch')).not.toBeInTheDocument();
    expect(within(shown()).queryByLabelText('Bandwidth')).not.toBeInTheDocument();
    expect(within(shown()).queryByLabelText(/Automatic gain control/)).not.toBeInTheDocument();
    // The capabilities list them as unsupported, drawn apart from the supported ones.
    await openSection(user, 'Capabilities');
    expect(within(shown()).getAllByText('Unsupported').length).toBeGreaterThanOrEqual(4);
  });

  it('does not offer the controls of a receiver whose capabilities were never read, and probes a free one on demand', async () => {
    const user = userEvent.setup();
    const closed = device({ capabilities: 'unknown' });
    const unknown: SdrCapabilitiesAnswer = { device: DEVICE_ID, source: 'unknown', observedAt: null, capabilities: null };
    const h = harness({ list: listOf({ ...closed, availability: CLOSED.availability }), capabilities: unknown });
    renderPage(h);
    await openSection(user, 'Capabilities');
    expect(await within(shown()).findByText(/never reported them/)).toBeInTheDocument();
    await openSection(user, 'Controls');
    expect(screen.queryByRole('button', { name: 'Apply' })).not.toBeInTheDocument();
    // A closed receiver says first how to reach its controls (found by the browser test).
    expect(within(shown()).getByText('Connect the receiver to see its settings and change them.')).toBeInTheDocument();
    // A free receiver can be probed to read them.
    await user.click(screen.getByRole('button', { name: 'Read from the device' }));
    expect(h.api.probeSdrDevice).toHaveBeenCalledWith(DEVICE_ID);
  });

  it('shows the last failure of a receiver, which the server sends as a code and a text (task 447)', async () => {
    const h = harness({ status: status({ lastError: { code: 'sdr.unsupported_setting', message: 'The unit has no Bias-T.' } }) });
    renderPage(h);
    expect(await screen.findByText('The unit has no Bias-T.')).toBeInTheDocument();
  });

  it('follows the sdr.status channel', async () => {
    const h = harness();
    renderPage(h);
    expect(await screen.findByText('41.5')).toBeInTheDocument();
    const pushed: SdrStatusChanged = {
      event: 'statusChanged',
      devices: [status({ temperature: { supported: true, valueC: 55 } })],
    };
    act(() => {
      (h.channels.get('sdr.status') as unknown as { onEvent: (event: { data: SdrStatusChanged }) => void }).onEvent({ data: pushed });
    });
    expect(await screen.findByText('55')).toBeInTheDocument();
  });

  it('opens the receiver and the section the address names', async () => {
    renderPage(harness({ list: listOf(device(), remote()) }), { path: `/sdr-manager/${encodeURIComponent(REMOTE_ID)}/capabilities` });
    expect(await screen.findByRole('heading', { name: 'Shed receiver', level: 2 })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Capabilities' })).toHaveAttribute('aria-selected', 'true');
  });
});

describe('SDR Manager: commands', () => {
  it('connects a free receiver, and disconnects an open one', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(CLOSED) });
    renderPage(h);
    const connect = await screen.findByRole('button', { name: 'Connect' });
    // The list the station answers after the command: the receiver is open.
    h.api.getSdrDevices.mockResolvedValue(listOf(device()));
    await user.click(connect);
    expect(h.api.connectSdrDevice).toHaveBeenCalledWith(DEVICE_ID);
    await user.click(await screen.findByRole('button', { name: 'Disconnect' }));
    expect(h.api.disconnectSdrDevice).toHaveBeenCalledWith(DEVICE_ID);
  });

  it('says why a connection was refused', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(CLOSED) });
    h.api.connectSdrDevice.mockRejectedValueOnce(refusal('sdr.device_busy', 'busy'));
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('The receiver is open in another program.')).toBeInTheDocument();
  });

  it('tunes: only the changed field is sent', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await openSection(user, 'Controls');
    const frequency = await screen.findByLabelText('Center frequency');
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
    await user.clear(frequency);
    await user.type(frequency, '137.9125');
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { frequencyHz: 137_912_500 });
    });
  });

  it('refuses a frequency the receiver cannot tune to without sending it', async () => {
    const user = userEvent.setup();
    const h = harness({ capabilities: BARE });
    renderPage(h);
    await openSection(user, 'Controls');
    const frequency = await screen.findByLabelText('Center frequency');
    await user.clear(frequency);
    await user.type(frequency, '5');
    expect(await screen.findByText('The receiver does not accept this value.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
  });

  it('shows the refusal of the station with its reason and the field', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.api.changeSdrSettings.mockRejectedValueOnce(
      new ApiClientError({
        kind: 'api',
        code: 'sdr.out_of_range',
        message: 'frequencyHz 1 is outside',
        status: 400,
        errorClass: 'invalid-input',
        requestId: 'r',
        fields: [{ field: 'frequencyHz', code: 'sdr.out_of_range', message: 'The receiver accepts 1 MHz to 6 GHz.' }],
      }),
    );
    renderPage(h);
    await openSection(user, 'Controls');
    const frequency = await screen.findByLabelText('Center frequency');
    await user.clear(frequency);
    await user.type(frequency, '100');
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    expect(await screen.findByText('The receiver was not changed')).toBeInTheDocument();
  });

  it('asks for the first configuration of a receiver that was never configured, with the three fields together', async () => {
    const user = userEvent.setup();
    const h = harness({ status: status({ settings: null }) });
    renderPage(h);
    await openSection(user, 'Controls');
    expect(await screen.findByText(/never configured/)).toBeInTheDocument();
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Apply the first configuration' }));
    await waitFor(() => {
      const [, sent] = h.api.changeSdrSettings.mock.calls[0] as [string, SdrSettingsRequest];
      expect(Object.keys(sent).sort()).toEqual(['frequencyHz', 'gain', 'sampleRateSps']);
      expect(sent.frequencyHz).toBe(137_500_000);
      expect(sent.sampleRateSps).toBe(2_400_000);
    });
  });
});

describe('SDR Manager: Bias-T and the owner pipeline', () => {
  it('asks for confirmation before it powers the antenna input, and sends nothing when it is cancelled', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await openSection(user, 'Controls');
    await user.click(await screen.findByRole('switch', { name: /Bias-T/ }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/can be damaged/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
    await user.click(screen.getByRole('switch', { name: /Bias-T/ }));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Switch it on' }));
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { biasTee: true });
    });
  });

  it('switches the Bias-T off without a confirmation', async () => {
    const user = userEvent.setup();
    const on = status({ biasTee: { support: 'supported', enabled: true, provenance: 'commanded', storedChoice: true } });
    const h = harness({ status: on });
    renderPage(h);
    await openSection(user, 'Controls');
    const toggle = await screen.findByRole('switch', { name: /Bias-T/ });
    expect(toggle).toBeChecked();
    expect(screen.getByText(/last one commanded, not a measurement/)).toBeInTheDocument();
    fireEvent.click(toggle);
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { biasTee: false });
    });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('locks the controls of a receiver a pipeline is using and names the pipeline', async () => {
    const user = userEvent.setup();
    const owned = device({
      availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner: { pipeline: 'goes-main' } },
    });
    renderPage(harness({ list: listOf(owned) }));
    expect(await screen.findByText('The pipeline goes-main is using this receiver: stop it to disconnect.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Disconnect' })).toBeDisabled();
    await openSection(user, 'Controls');
    expect(await screen.findByText('Settings are locked')).toBeInTheDocument();
    expect(screen.getByLabelText('Center frequency')).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
  });

  it('under a pipeline that lets them change, unlocks only the gain, the AGC and the Bias-T (task 262)', async () => {
    const user = userEvent.setup();
    const owned = device({
      availability: {
        state: 'owned',
        lifecycle: 'streaming',
        standardState: 'Running',
        reason: null,
        owner: { pipeline: 'goes-main', liveSettings: ['gain', 'agc', 'biasTee'] },
      },
    });
    const h = harness({ list: listOf(owned) });
    renderPage(h);
    await openSection(user, 'Controls');
    expect(await screen.findByText('Receiving: only gain, AGC and Bias-T can change')).toBeInTheDocument();
    expect(screen.getByLabelText('Center frequency')).toBeDisabled();
    expect(screen.getByLabelText('Sample rate')).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Disconnect' })).toBeDisabled();
    expect(screen.getByRole('switch', { name: 'Automatic gain control' })).toBeEnabled();
    expect(screen.getByRole('switch', { name: 'Power the antenna input (Bias-T)' })).toBeEnabled();
    // A change of the AGC alone is sent, and only it.
    await user.click(screen.getByRole('switch', { name: 'Automatic gain control' }));
    await user.click(screen.getByRole('button', { name: 'Apply' }));
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { agc: { mode: 'auto' } });
    });
  });

  it('under a pipeline that lets nothing change, keeps the gain, the AGC and the Bias-T locked too', async () => {
    const user = userEvent.setup();
    const owned = device({
      availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner: { pipeline: 'goes-main', liveSettings: [] } },
    });
    renderPage(harness({ list: listOf(owned) }));
    await openSection(user, 'Controls');
    expect(await screen.findByText('Settings are locked')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Automatic gain control' })).toBeDisabled();
    expect(screen.getByRole('switch', { name: 'Power the antenna input (Bias-T)' })).toBeDisabled();
  });

  it('disables a setting the receiver cannot change while it receives, and says so', async () => {
    const user = userEvent.setup();
    const streaming = device({
      availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner: null },
    });
    renderPage(harness({ list: listOf(streaming), capabilities: BARE }));
    await openSection(user, 'Controls');
    expect(await screen.findByLabelText('Sample rate')).toBeDisabled();
    expect(screen.getByLabelText('Center frequency')).toBeEnabled();
    expect(screen.getAllByText('This receiver cannot change this setting while it receives.').length).toBeGreaterThan(0);
  });
});

describe('SDR Manager: accessibility', () => {
  it('has no detectable violation with the controls open', async () => {
    const user = userEvent.setup();
    const { container } = renderPage(harness());
    await openSection(user, 'Controls');
    await screen.findByLabelText('Center frequency');
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('has no detectable violation with the settings open', async () => {
    const user = userEvent.setup();
    const { container } = renderPage(harness({ devices: { [DEVICE_ID]: STORED } }));
    await openSection(user, 'Settings');
    await screen.findByRole('button', { name: 'Save' });
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('SDR Manager: language', () => {
  it('renders in Brazilian Portuguese', async () => {
    const user = userEvent.setup();
    renderPage(harness(), { language: 'pt-BR' });
    expect(await screen.findByText('Temperatura')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Capacidades' })).toBeInTheDocument();
    await openSection(user, 'Controles');
    expect(await screen.findByRole('button', { name: 'Aplicar' })).toBeInTheDocument();
  });
});

// A type-only reference keeps the capabilities import honest if the fixture shape changes.
export type _Capabilities = SdrCapabilities;

describe('SDR Manager: permissions', () => {
  it('shows the devices without the operate controls to a user who cannot control the SDR, and with them to one who can', async () => {
    const h = harness({ list: listOf(CLOSED) });
    const view = renderCollectionScreen(
      <PermissionsProvider granted={new Set(['sdr.view'])}>
        <SdrManagerPage services={h.services} />
      </PermissionsProvider>,
      'sdr-manager',
    );
    expect((await screen.findAllByText('Simulated receiver')).length).toBeGreaterThan(0);
    expect(screen.queryByRole('button', { name: 'Connect' })).toBeNull();
    expect(screen.queryByRole('button', { name: /Refresh/ })).toBeNull();
    // Nor the live controls, nor the configuration it cannot read.
    expect(screen.queryByRole('tab', { name: 'Controls' })).toBeNull();
    expect(h.api.getConfig).not.toHaveBeenCalled();
    view.unmount();
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['sdr.view', 'sdr.control'])}>
        <SdrManagerPage services={h.services} />
      </PermissionsProvider>,
      'sdr-manager',
    );
    expect(await screen.findByRole('button', { name: 'Connect' })).toBeInTheDocument();
  });
});

// ---- remote sources (task 283) --------------------------------------------------------------------

const REMOTE_ID = 'rtltcp:net:shed';

/** A remote source as the list describes it. */
function remote(extra: Partial<NonNullable<SdrDevice['remote']>> = {}, device_: Partial<SdrDevice> = {}): SdrDevice {
  return device({
    id: REMOTE_ID,
    driver: 'rtltcp',
    manufacturer: '',
    model: '',
    serial: null,
    simulated: false,
    configured: false,
    availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
    capabilities: 'unknown',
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
      attempt: 0,
      nextAttemptInMs: null,
      ...extra,
    },
    ...device_,
  });
}

const reconnecting = (extra: Partial<NonNullable<SdrDevice['remote']>> = {}) =>
  remote(
    { attempt: 3, nextAttemptInMs: 8000, unreachable: { code: 'sdr.connection_refused', message: 'refused' }, ...extra },
    {
      availability: {
        state: 'owned',
        lifecycle: 'reconnecting',
        standardState: 'Warning',
        reason: { code: 'sdr.connection_refused', message: 'refused' },
        owner: null,
      },
    },
  );

describe('SDR Manager: remote sources', () => {
  it('shows where a remote source is, under the name its administrator gave it', async () => {
    renderPage(harness({ list: listOf(remote()) }));
    expect((await screen.findAllByText('Shed receiver')).length).toBeGreaterThan(0);
    expect(screen.getByText('Remote · rtl_tcp')).toBeInTheDocument();
    expect(screen.getByText('pi.lan:1234')).toBeInTheDocument();
    expect(screen.getByText('Not connected.')).toBeInTheDocument();
    // A remote source has no serial of its own to show.
    expect(screen.queryByText(/^Serial:/)).toBeNull();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('puts an IPv6 address in brackets', async () => {
    renderPage(harness({ list: listOf(remote({ host: '2001:db8::7' })) }));
    expect(await screen.findByText('[2001:db8::7]:1234')).toBeInTheDocument();
  });

  it('says a source is reconnecting with the attempt, the failure in plain words and a countdown, and offers Disconnect', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      renderPage(harness({ list: listOf(reconnecting()) }));
      expect(await screen.findByText('Reconnecting: attempt 3, next try in 8 s.')).toBeInTheDocument();
      expect(screen.getByText('Last failure: The server refused the connection: nothing listens on that port.')).toBeInTheDocument();
      // Nothing to connect: the source is owned, and Disconnect cancels the reconnection.
      expect(screen.queryByRole('button', { name: 'Connect' })).toBeNull();
      expect(screen.getByRole('button', { name: 'Disconnect' })).toBeInTheDocument();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5000);
      });
      expect(screen.getByText('Reconnecting: attempt 3, next try in 3 s.')).toBeInTheDocument();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(4000);
      });
      expect(screen.getByText('Reconnecting: attempt 3, trying now.')).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows a source whose driver this build cannot open with its standard state, never as working', async () => {
    renderPage(
      harness({
        list: listOf(
          remote({
            protocol: 'spyserver',
            driverState: 'Not Implemented',
            driverReason: { code: 'sdr.driver_not_compiled', message: 'not compiled' },
          }),
        ),
      }),
    );
    expect((await screen.findAllByText('Not Implemented')).length).toBeGreaterThan(0);
    expect(screen.getByText('This build does not include the driver of this protocol.')).toBeInTheDocument();
    expect(screen.queryByText('Connected.')).toBeNull();
  });

  it('warns when the receiver behind the address changed', async () => {
    const changed = remote(
      { server: { manufacturer: 'rtl_tcp', model: 'E4000 (14 gains)', serial: null } },
      {
        availability: {
          state: 'owned',
          lifecycle: 'connected',
          standardState: 'Warning',
          reason: { code: 'device.identity_changed', message: 'The server now serves another receiver' },
          owner: null,
        },
      },
    );
    renderPage(harness({ list: listOf(changed) }));
    expect(await screen.findByText('The receiver behind this address changed')).toBeInTheDocument();
    expect(screen.getByText(/now serves rtl_tcp E4000 \(14 gains\)/)).toBeInTheDocument();
  });

  it('shows the data a connected source receives, and a read-only receiver with its controls disabled', async () => {
    const user = userEvent.setup();
    const connected = remote({}, { availability: { state: 'owned', lifecycle: 'connected', standardState: 'Available', reason: null, owner: null } });
    const h = harness({
      list: listOf(connected),
      capabilities: SIMULATED,
      status: status({
        device: REMOTE_ID,
        readOnly: true,
        remote: { nextAttemptInMs: null, receivedBytesPerSecond: 4_096_000 },
      }),
    });
    renderPage(h);
    expect(await screen.findByText('Data received: 32.8 Mbit/s')).toBeInTheDocument();
    expect(screen.getByText('Read only')).toBeInTheDocument();
    expect(screen.getByText('Another client controls this receiver')).toBeInTheDocument();
    await openSection(user, 'Controls');
    // The server's values are shown and none can be changed from here.
    expect(screen.getByRole('textbox', { name: 'Center frequency' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
    expect(screen.getByRole('switch', { name: /Bias-T/ })).toBeDisabled();
  });

  it('does not show a refusal for a Connect to a server that does not answer: the source is reconnecting', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(remote()) });
    h.api.connectSdrDevice.mockRejectedValueOnce(
      new ApiClientError({ kind: 'api', code: 'device.reconnecting', message: 'reconnecting', status: 503, errorClass: 'temporarily_unavailable', requestId: 'r' }),
    );
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Connect' }));
    await waitFor(() => {
      expect(h.api.getSdrDevices).toHaveBeenCalledTimes(2);
    });
    expect(screen.queryByText('The station refused the command')).toBeNull();
  });
});

// ---- receiver settings (task 327) -----------------------------------------------------------------

/** An entry of `sdr.devices` for the simulated receiver, with its receiver settings. */
const STORED = {
  connectAtStartup: true,
  reconnect: { enabled: true, initialIntervalMs: 1000, maxIntervalMs: 30000 },
  settings: {
    frequencyHz: 137_100_000,
    sampleRate: 2_400_000,
    bandwidthHz: null,
    gain: { mode: 'overall', db: 20 },
    agc: null,
    format: 'cs16',
    deviceSettings: {},
  },
  biasTee: false,
  recordAtStartup: false,
};

/** A source of `sdr.remoteSources` as stored. */
const SHED_SOURCE = {
  id: 'shed',
  name: 'Shed receiver',
  protocol: 'rtltcp',
  host: 'pi.lan',
  port: 1234,
  connectTimeoutMs: 5000,
  inactivityTimeoutMs: 5000,
  reconnect: { enabled: true, initialIntervalMs: 2000, maxIntervalMs: 60000 },
  options: { 'rtltcp.biasTeeFork': false },
};

/** The `sdr` section the last save sent. */
function savedSdr(h: Harness): Record<string, unknown> {
  const call = h.api.saveConfigSection.mock.calls.at(-1) as [string, Record<string, unknown>, string];
  expect(call[0]).toBe('sdr');
  return call[1];
}

/** Saves the Settings section and accepts the confirmation of a change that affects the reception. */
async function saveSettings(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Save' }));
  await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save the change' }));
}

describe('Receivers: the settings of a receiver', () => {
  it('edits the settings of Configuration → SDR in groups and saves this receiver alone, with the reception confirmation', async () => {
    const user = userEvent.setup();
    const other = { ...STORED, connectAtStartup: false };
    const h = harness({ devices: { [DEVICE_ID]: STORED, 'rtlsdr:sn:other': other } });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings` });
    // Groups: connection, reception, calibration (the settings particular to the model).
    expect(await screen.findByRole('button', { name: 'Connection' })).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: 'Reception' }));
    await user.click(screen.getByRole('button', { name: 'Calibration' }));
    expect(screen.getByLabelText('Frequency correction (ppm)')).toBeInTheDocument();
    // The frequency is typed in megahertz, as in the dialog.
    const frequency = screen.getByLabelText('Center frequency');
    expect(frequency).toHaveValue('137.1');
    await user.clear(frequency);
    await user.type(frequency, '137.9');
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    await saveSettings(user);
    await waitFor(() => {
      expect(h.api.saveConfigSection).toHaveBeenCalledTimes(1);
    });
    const devices = savedSdr(h)['devices'] as Record<string, { settings: { frequencyHz: number; gain: unknown } }>;
    expect(devices[DEVICE_ID]?.settings.frequencyHz).toBe(137_900_000);
    expect(devices[DEVICE_ID]?.settings.gain).toEqual({ mode: 'overall', db: 20 });
    // The other receiver is sent as stored.
    expect(devices['rtlsdr:sn:other']).toEqual(other);
  });

  it('declines the save when the confirmation is cancelled', async () => {
    const user = userEvent.setup();
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings` });
    await user.click(await screen.findByRole('switch', { name: 'Connect when the station starts' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(h.api.saveConfigSection).not.toHaveBeenCalled();
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
  });

  it('puts a refusal of the server on the field it is about', async () => {
    const user = userEvent.setup();
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    h.api.saveConfigSection.mockRejectedValueOnce(
      new ApiClientError({
        kind: 'api',
        code: 'config.invalid',
        message: 'invalid',
        status: 400,
        errorClass: 'invalid_input',
        requestId: 'r',
        fields: [{ field: `sdr.devices.${DEVICE_ID}.reconnect.maxIntervalMs`, code: 'config.out_of_range', message: 'Too long.' }],
      }),
    );
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings` });
    await user.click(await screen.findByRole('switch', { name: 'Connect when the station starts' }));
    await saveSettings(user);
    expect(await screen.findByLabelText('Longest wait between attempts')).toHaveAccessibleDescription(/outside the accepted range/);
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
  });

  it('checks a value the receiver does not accept before the save', async () => {
    const user = userEvent.setup();
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings` });
    await user.click(await screen.findByRole('button', { name: 'Reception' }));
    const frequency = screen.getByLabelText('Center frequency');
    await user.clear(frequency);
    await user.type(frequency, '0.5');
    expect(screen.getByText('Enter a value the receiver accepts.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  it('asks before a save switches the Bias-T on, and sends nothing when it is cancelled', async () => {
    const user = userEvent.setup();
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings` });
    await user.click(await screen.findByRole('button', { name: 'Reception' }));
    await user.click(screen.getByRole('switch', { name: 'Power the antenna input (Bias-T)' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/can be damaged/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(h.api.validateConfigSection).not.toHaveBeenCalled();
  });

  it('in the Simple mode hides the sample rate and the stages, and says how many settings Advanced has', async () => {
    const user = userEvent.setup();
    const stages = { ...STORED, settings: { ...STORED.settings, gain: { mode: 'stages', stages: [{ stage: 'lna', db: 10 }, { stage: 'vga', index: 3 }] } } };
    const h = harness({ devices: { [DEVICE_ID]: stages } });
    renderCollectionScreen(<SdrManagerPage services={h.services} />, 'sdr-manager', {
      path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings`,
      mode: 'simple',
    });
    await user.click(await screen.findByRole('button', { name: 'Reception' }));
    expect(screen.getByLabelText('Center frequency')).toBeInTheDocument();
    expect(screen.queryByLabelText('Sample rate')).toBeNull();
    expect(screen.queryByLabelText('Gain of stage lna')).toBeNull();
    expect(screen.getByText(/more settings are shown in Advanced mode/)).toBeInTheDocument();
  });

  it('shows the stages of the gain only in the stages mode', async () => {
    const user = userEvent.setup();
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings` });
    await user.click(await screen.findByRole('button', { name: 'Reception' }));
    expect(screen.queryByLabelText('Gain of stage lna')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Gain control'), 'stages');
    expect(screen.getByLabelText('Gain of stage lna')).toBeInTheDocument();
    expect(screen.queryByLabelText('Overall gain')).toBeNull();
  });

  it('edits the connection of a remote source and saves the list of sources with this one changed', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(remote()), remoteSources: [SHED_SOURCE] });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(REMOTE_ID)}/settings` });
    const host = await screen.findByLabelText('Host');
    expect(host).toHaveValue('pi.lan');
    // The SpyServer format belongs to the other protocol.
    expect(screen.queryByLabelText('Format sent over the network')).toBeNull();
    await user.clear(host);
    await user.type(host, 'shed.lan');
    await saveSettings(user);
    await waitFor(() => {
      expect(h.api.saveConfigSection).toHaveBeenCalledTimes(1);
    });
    const sources = savedSdr(h)['remoteSources'] as { host: string; port: number }[];
    expect(sources).toHaveLength(1);
    expect(sources[0]?.host).toBe('shed.lan');
    expect(sources[0]?.port).toBe(1234);
    expect(savedSdr(h)['devices']).toEqual({});
  });

  it('lists a configured receiver that is not detected, with its settings', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(device()), devices: { 'rtlsdr:sn:0042': STORED } });
    renderPage(h);
    expect(await screen.findByText('rtlsdr:sn:0042')).toBeInTheDocument();
    await user.click(screen.getByText('rtlsdr:sn:0042'));
    expect(await screen.findByText(/configured but the station does not detect it now/)).toBeInTheDocument();
    expect(screen.getAllByText('Not detected').length).toBeGreaterThan(0);
    await openSection(user, 'Settings');
    expect(await screen.findByRole('switch', { name: 'Connect when the station starts' })).toBeChecked();
  });

  it('removes a configured receiver after asking', async () => {
    const user = userEvent.setup();
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Remove' }));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Remove' }));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save the change' }));
    await waitFor(() => {
      expect(savedSdr(h)['devices']).toEqual({});
    });
  });

  it('records the connection changes seen while the page is open', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(CLOSED) });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/history` });
    expect(await screen.findByText('No connection change since this page was opened.')).toBeInTheDocument();
    act(() => {
      (h.channels.get('sdr.devices') as unknown as { onEvent: (event: { data: unknown }) => void }).onEvent({
        data: { ...listOf(device()), event: 'devicesChanged', detected: [], removed: [] },
      });
    });
    expect(await screen.findByText('Life cycle: connected')).toBeInTheDocument();
    await openSection(user, 'Overview');
  });

  it.each(['table-panel', 'item-page'] as const)('draws the same receiver in the %s style', async (style) => {
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings`, style });
    // One group is shown at a time in the page style: the list beside it names them.
    if (style === 'item-page') fireEvent.click(await screen.findByRole('button', { name: /^Reception/ }));
    expect(await screen.findByLabelText('Center frequency')).toBeInTheDocument();
    expect(screen.queryByLabelText('Host')).toBeNull();
    expect(document.querySelector(`[data-style="${style}"]`)).not.toBeNull();
  });

  it('draws the same receiver in the levels style, one level per group', async () => {
    const user = userEvent.setup();
    const h = harness({ devices: { [DEVICE_ID]: STORED } });
    renderPage(h, { path: `/sdr-manager/${encodeURIComponent(DEVICE_ID)}/settings`, style: 'levels' });
    await user.click(await screen.findByRole('button', { name: /Reception/ }));
    expect(await screen.findByLabelText('Center frequency')).toBeInTheDocument();
    expect(screen.queryByLabelText('Host')).toBeNull();
  });
});

const FILE_ID = 'file:sn:noaa19';
/** The files of `sdr.playbackFiles` as stored. */
const FILES = {
  noaa19: { path: 'playback/noaa19.raw', format: 'cs16', sampleRate: 2_048_000, frequencyHz: 137_100_000 },
  meteor: { path: 'playback/meteor.raw', format: 'cu8', sampleRate: 1_024_000, frequencyHz: 137_900_000 },
};
/** The device the file driver lists for a declared file. */
const FILE_DEVICE = device({
  id: FILE_ID,
  driver: 'file',
  manufacturer: null,
  model: 'IQ file',
  serial: 'noaa19',
  simulated: false,
  availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
});
const filePath = (id: string) => `/sdr-manager/${encodeURIComponent(id)}/settings`;
/** The `playbackFiles` value of the last save. */
const savedFiles = (h: Harness) => savedSdr(h)['playbackFiles'];

/** Saves the open Settings section and accepts the confirmation of a change that affects the reception, if one is asked. */
async function saveFile(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Save' }));
  const confirm = await screen.findByRole('dialog').catch(() => null);
  if (confirm !== null) await user.click(within(confirm).getByRole('button', { name: 'Save the change' }));
}

describe('Receivers: raw IQ files (task 328)', () => {
  it('lists each declared file as a receiver, with its state, file, format and the reception that uses it', async () => {
    const user = userEvent.setup();
    const h = harness({
      list: listOf(device(), FILE_DEVICE),
      playbackFiles: FILES,
      instances: { 'noaa-apt': { plugin: 'apt', source: { file: 'noaa19' } } },
    });
    renderPage(h);
    await user.click(await screen.findByText('noaa19'));
    const body = shown();
    expect(within(body).getByText('playback/noaa19.raw')).toBeInTheDocument();
    expect(within(body).getByText('cs16')).toBeInTheDocument();
    expect(within(body).getByText('2,048,000 S/s')).toBeInTheDocument();
    expect(within(body).getByText('noaa-apt')).toBeInTheDocument();
    // The live controls are not offered for a file.
    expect(screen.queryByRole('tab', { name: 'Controls' })).toBeNull();
  });

  it('lists a declared file the device list does not have yet, and says a file without a declaration has no settings', async () => {
    const user = userEvent.setup();
    const stray = device({ ...FILE_DEVICE, id: 'file:sn:stray', serial: 'stray' });
    const h = harness({ list: listOf(device(), stray), playbackFiles: FILES });
    renderPage(h, { path: filePath('file:sn:stray') });
    expect(await screen.findByText(/is not declared in the configuration, so it has no settings here/)).toBeInTheDocument();
    expect(screen.getAllByText('meteor').length).toBeGreaterThan(0);
    await user.click(screen.getAllByText('meteor')[0] as HTMLElement);
    expect(await screen.findAllByText('Not detected')).not.toHaveLength(0);
  });

  it('edits the settings of a file and saves this file alone, the others as stored', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(FILE_DEVICE), playbackFiles: FILES });
    renderPage(h, { path: filePath(FILE_ID) });
    const path = await screen.findByLabelText('Path');
    await user.clear(path);
    await user.type(path, 'playback/noaa19-b.raw');
    const frequency = screen.getByLabelText('Center frequency');
    expect(frequency).toHaveValue('137.1');
    await user.clear(frequency);
    await user.type(frequency, '137.62');
    await user.selectOptions(screen.getByLabelText('Sample format'), 'cf32');
    await saveFile(user);
    await waitFor(() => {
      expect(h.api.saveConfigSection).toHaveBeenCalledTimes(1);
    });
    expect(savedFiles(h)).toEqual({
      noaa19: { path: 'playback/noaa19-b.raw', format: 'cf32', sampleRate: 2_048_000, frequencyHz: 137_620_000 },
      meteor: FILES.meteor,
    });
  });

  it('checks the rate before the save, and puts a refusal of the server on its field', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(FILE_DEVICE), playbackFiles: FILES });
    h.api.saveConfigSection.mockRejectedValueOnce(
      new ApiClientError({
        kind: 'api',
        code: 'config.invalid',
        message: 'invalid',
        status: 400,
        errorClass: 'invalid_input',
        requestId: 'r',
        fields: [{ field: 'sdr.playbackFiles.noaa19.path', code: 'config.invalid_format', message: 'Path refused.' }],
      }),
    );
    renderPage(h, { path: filePath(FILE_ID) });
    const rate = await screen.findByLabelText('Sample rate');
    await user.clear(rate);
    await user.type(rate, '0');
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
    await user.clear(rate);
    await user.type(rate, '2400000');
    const path = screen.getByLabelText('Path');
    await user.clear(path);
    await user.type(path, 'elsewhere/a.raw');
    await saveFile(user);
    expect(await screen.findByLabelText('Path')).toHaveAccessibleDescription(/does not have the required format/);
    expect(screen.getByText('2 unsaved changes')).toBeInTheDocument();
  });

  it('adds a file from its dialog, refuses a name another file has, and saves the expected entry', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(device()), playbackFiles: FILES });
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Add a raw IQ file' }));
    const dialog = await screen.findByRole('dialog', { name: 'New raw IQ file' });
    const type = (label: string, value: string) => {
      fireEvent.change(within(dialog).getByLabelText(new RegExp(`^${label}`)), { target: { value } });
    };
    type('Name', 'noaa19');
    expect(within(dialog).getByText('Another file already has this name.')).toBeInTheDocument();
    type('Name', 'noaa18');
    type('Path', 'playback/noaa18.raw');
    type('Sample rate', '2048000');
    type('Center frequency', '137.9125');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(h.api.saveConfigSection).toHaveBeenCalledTimes(1);
    });
    expect(savedFiles(h)).toEqual({
      ...FILES,
      noaa18: { path: 'playback/noaa18.raw', format: 'cu8', sampleRate: 2_048_000, frequencyHz: 137_912_500 },
    });
  });

  it('removes a file after asking, and says the file itself is not deleted', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(FILE_DEVICE), playbackFiles: FILES });
    renderPage(h, { path: filePath(FILE_ID) });
    await user.click(await screen.findByRole('button', { name: 'Remove' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/The file noaa19 is no longer declared for playback/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Remove' }));
    await waitFor(() => {
      expect(savedFiles(h)).toEqual({ meteor: FILES.meteor });
    });
  });

  it('has no accessibility violation with the file settings open, in both themes', async () => {
    const h = harness({ list: listOf(FILE_DEVICE), playbackFiles: FILES });
    renderPage(h, { path: filePath(FILE_ID) });
    expect(await screen.findByLabelText('Path')).toBeInTheDocument();
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset['theme'] = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset['theme'];
  });
});

describe('Receivers: every receiver option of the schema is editable (task 328)', () => {
  const texts = { t: createTranslator({ language: 'en', development: false }).t, formatNumber: (value: number) => String(value) };

  it('offers a field for each option of a raw IQ file the schema describes, and writes each back', () => {
    const field = SCHEMA.fields.find((entry) => entry.key === 'sdr.playbackFiles');
    const metadata = field === undefined ? null : playbackMetadata(field);
    if (field === undefined || metadata === null) throw new Error('the schema describes no playback files');
    const described = (field.items?.value.options ?? []).map((option) => option.name).sort();
    expect(described).toEqual(['format', 'frequencyHz', 'path', 'sampleRate']);
    const rows = [{ name: 'a', path: 'p', format: 'cu8', sampleRate: 1, frequencyHz: 1 }];
    const groups = playbackSettingsGroups({ rows, index: 0, metadata }, texts);
    const offered = groups.flatMap((group) => group.fields.map((entry) => entry.option));
    for (const option of described) expect(offered, option).toContain(`file:${option}`);
    // The name of an entry is its key: a fact, and a rename is a remove and an add.
    expect(groups[0]?.fields[0]?.control.type).toBe('choice');
    const changes = {
      'file:path': 'q',
      'file:format': 'cf32',
      'file:sampleRate': 2,
      'file:frequencyHz': 3,
    };
    const applied = applyPlaybackChanges({ rows, index: 0 }, 'playbackFiles', changes);
    expect(applied).toEqual({ ok: true, changes: { playbackFiles: { a: { path: 'q', format: 'cf32', sampleRate: 2, frequencyHz: 3_000_000 } } } });
  });

  it('offers a field for each option of an entry of sdr.devices and of a row of sdr.remoteSources', () => {
    // The schema describes both as opaque entries; their options are those of the structs of
    // `crates/swr-config/src/schema/sdr.rs`, written here by their path in the stored entry.
    const DEVICE_OPTIONS = [
      'connectAtStartup',
      'recordAtStartup',
      'biasTee',
      'reconnect.enabled',
      'reconnect.initialIntervalMs',
      'reconnect.maxIntervalMs',
      'settings.frequencyHz',
      'settings.sampleRate',
      'settings.bandwidthHz',
      'settings.gain',
      'settings.agc',
      'settings.format',
    ];
    const REMOTE_OPTIONS = [
      'id',
      'name',
      'protocol',
      'host',
      'port',
      'format',
      'biasTeeFork',
      'connectTimeoutS',
      'inactivityTimeoutS',
      'reconnectEnabled',
      'initialIntervalS',
      'maxIntervalS',
    ];
    const caps = SIMULATED.capabilities as SdrCapabilities;
    const entry = { ...STORED, settings: { ...STORED.settings, bandwidthHz: 200_000, agc: 'auto' } };
    const input = {
      deviceId: DEVICE_ID,
      entries: { [DEVICE_ID]: entry },
      remotes: remotesFromJson([SHED_SOURCE]),
      remoteIndex: -1,
      capabilities: caps,
      needs: null,
    };
    const offered = receiverSettingsGroups(input, texts).flatMap((group) => group.fields.map((field) => field.option));
    for (const path of DEVICE_OPTIONS) {
      expect(
        offered.some((option) => option === `device:${path}` || option.startsWith(`device:${path}.`)),
        path,
      ).toBe(true);
    }
    const remote = { ...input, deviceId: 'rtltcp:net:shed', entries: {}, remoteIndex: 0 };
    const remoteOffered = receiverSettingsGroups(remote, texts).flatMap((group) => group.fields.map((field) => field.option));
    for (const key of REMOTE_OPTIONS) expect(remoteOffered, key).toContain(`remote:${key}`);
  });
});

describe('Receivers: Refresh and remote sources (moved from Configuration → SDR, task 328)', () => {
  it('disables Refresh with a progress text while the search runs, then shows what it found', async () => {
    const user = userEvent.setup();
    let finish: (value: SdrRescan) => void = () => undefined;
    const h = harness({ list: listOf() });
    h.api.rescanSdrDevices.mockReturnValue(
      new Promise<SdrRescan>((resolve) => {
        finish = resolve;
      }),
    );
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Refresh' }));
    const busy = await screen.findByRole('button', { name: 'Searching…' });
    expect(busy).toBeDisabled();
    await act(async () => {
      finish({ ...listOf(device()), scan: { added: 1, removed: 0, changed: 0, postponedDrivers: [] } });
      await Promise.resolve();
    });
    expect(await screen.findByText('Search finished: 1 added, 0 removed.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeEnabled();
    expect(h.api.rescanSdrDevices).toHaveBeenCalledTimes(1);
  });

  it('says when nothing changed and when a driver was postponed', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf() });
    h.api.rescanSdrDevices.mockResolvedValue({ ...listOf(), scan: { added: 0, removed: 0, changed: 0, postponedDrivers: ['airspy'] } });
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Refresh' }));
    expect(await screen.findByText('Search finished: no change.')).toBeInTheDocument();
    expect(screen.getByText(/The search of airspy was postponed/)).toBeInTheDocument();
  });

  it.each([
    ['api.rescan_in_progress', 409, 'Another search is running. Wait for it to finish.'],
    ['api.rescan_rate_limited', 429, 'A search finished a moment ago. Wait a few seconds and try again.'],
  ])('shows the reason of a refusal (%s)', async (code, httpStatus, message) => {
    const user = userEvent.setup();
    const h = harness({ list: listOf() });
    h.api.rescanSdrDevices.mockRejectedValue(new ApiClientError({ kind: 'api', code, message: 'refused', status: httpStatus }));
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Refresh' }));
    expect(await screen.findByText('The search did not run')).toBeInTheDocument();
    expect(screen.getByText(message)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeEnabled();
  });

  it('adds a remote source with the defaults of its protocol from its dialog', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(device()) });
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Add a remote receiver' }));
    const dialog = await screen.findByRole('dialog', { name: 'New remote receiver' });
    const type = (label: string, value: string) => {
      fireEvent.change(within(dialog).getByLabelText(new RegExp(`^${label}`)), { target: { value } });
    };
    type('Name', 'Roof Pi');
    type('Identifier', 'roof');
    type('Host', '192.168.1.20');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    // A source that is new affects no reception, but the confirmation is accepted if the station asks it.
    const confirm = await screen.findByRole('button', { name: 'Save the change' }).catch(() => null);
    if (confirm !== null) fireEvent.click(confirm);
    await waitFor(() => {
      expect(h.api.saveConfigSection).toHaveBeenCalledTimes(1);
    });
    expect(savedSdr(h)['remoteSources']).toEqual([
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

  it('tests the saved source and shows what the server greets with, or why it cannot be reached', async () => {
    const user = userEvent.setup();
    const answers: SdrRemoteTest[] = [
      { sourceId: 'shed', protocol: 'rtltcp', host: 'pi.lan', port: 1234, ok: true, elapsedMs: 42, server: { manufacturer: 'rtl_tcp', model: 'R820T (29 gains)', serial: null }, reason: null },
      { sourceId: 'shed', protocol: 'rtltcp', host: 'pi.lan', port: 1234, ok: false, elapsedMs: 3, server: null, reason: { code: 'sdr.connection_refused', message: 'refused' } },
    ];
    const h = harness({ list: listOf(remote()), remoteSources: [SHED_SOURCE] });
    for (const answer of answers) h.api.testRemoteSource.mockResolvedValueOnce(answer);
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Test connection' }));
    expect(h.api.testRemoteSource).toHaveBeenCalledWith('shed');
    expect(await screen.findByText('The server answered in 42 ms')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Test connection' }));
    expect(await screen.findByText('The server could not be reached')).toBeInTheDocument();
  });
});
