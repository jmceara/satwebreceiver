// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import capabilitiesSample from '../../../../tests/data/api/sdr-capabilities.json';
import { ApiClientError } from '../../api/errors';
import type { SocketSubscriber } from '../../api/socket';
import type {
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrDevice,
  SdrDeviceList,
  SdrDeviceStatus,
  SdrSettingsRequest,
  SdrStatusChanged,
} from '../../api/types';
import { PermissionsProvider } from '../../app/permissions';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { SdrManagerPage } from './SdrManagerPage';
import type { SdrManagerServices } from './services';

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

function harness(
  options: { list?: SdrDeviceList; status?: SdrDeviceStatus; capabilities?: SdrCapabilitiesAnswer } = {},
): Harness {
  const current = { status: options.status ?? status() };
  const api = {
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

function renderPage(h: Harness, language?: 'en' | 'pt-BR') {
  return render(
    <TestProviders language={language}>
      <SdrManagerPage services={h.services} />
    </TestProviders>,
  );
}

async function openDetails(user: ReturnType<typeof userEvent.setup>, name = 'Simulated receiver') {
  await user.click(await screen.findByRole('button', { name: `Details of ${name}` }));
}

const refusal = (code: string, message: string) =>
  new ApiClientError({ kind: 'api', code, message, status: 409, errorClass: 'conflict', requestId: 'r' });

describe('SDR Manager: the list and the detail', () => {
  it('lists the devices with their facts, and shows the capabilities and the status of the chosen one', async () => {
    const user = userEvent.setup();
    renderPage(harness());
    expect(await screen.findByText('Simulated receiver')).toBeInTheDocument();
    expect(screen.getByText('Simulated')).toBeInTheDocument();
    expect(screen.getByText('****demo')).toBeInTheDocument();
    await openDetails(user);
    const capabilities = (await screen.findByText('Capabilities')).closest('.card') as HTMLElement;
    expect(within(capabilities).getByText(/Read by probing the receiver/)).toBeInTheDocument();
    expect(within(capabilities).getByText('auto')).toBeInTheDocument();
    expect(within(capabilities).getByText('Supported')).toBeInTheDocument();
    const state = (await screen.findByText('Temperature')).closest('div') as HTMLElement;
    expect(within(state).getByText('°C')).toBeInTheDocument();
    expect(screen.getByText(/Detected by the driver of the station: 2 events, 4,096 samples/)).toBeInTheDocument();
  });

  it('shows every feature the receiver lacks as Unsupported and offers no control for it', async () => {
    const user = userEvent.setup();
    const h = harness({ capabilities: BARE, status: status({ biasTee: { support: 'unsupported', enabled: null, provenance: null, storedChoice: null }, temperature: { supported: false, valueC: null }, sampleLoss: null }) });
    renderPage(h);
    await openDetails(user);
    const settings = (await screen.findByText('Settings')).closest('.card') as HTMLElement;
    // Bandwidth, gain, AGC and Bias-T: said, never hidden, never simulated.
    expect(within(settings).getAllByText('Unsupported').length).toBeGreaterThanOrEqual(4);
    expect(within(settings).queryByRole('switch')).not.toBeInTheDocument();
    expect(within(settings).queryByLabelText('Bandwidth')).not.toBeInTheDocument();
    expect(within(settings).queryByLabelText(/Automatic gain control/)).not.toBeInTheDocument();
    // The status says the same of the temperature and of the lost samples.
    const facts = (await screen.findByText('Lost samples')).closest('dl') as HTMLElement;
    expect(within(facts).getAllByText('Unsupported')).toHaveLength(2);
  });

  it('does not offer the controls of a receiver whose capabilities were never read', async () => {
    const user = userEvent.setup();
    const closed = device({ capabilities: 'unknown' });
    const unknown: SdrCapabilitiesAnswer = { device: DEVICE_ID, source: 'unknown', observedAt: null, capabilities: null };
    const h = harness({ list: listOf({ ...closed, availability: CLOSED.availability }), capabilities: unknown });
    renderPage(h);
    await openDetails(user);
    expect(await screen.findByText('The capabilities are not known')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Apply' })).not.toBeInTheDocument();
    // A free receiver can be probed to read them.
    await user.click(screen.getByRole('button', { name: 'Read from the device' }));
    expect(h.api.probeSdrDevice).toHaveBeenCalledWith(DEVICE_ID);
  });

  it('follows the sdr.status channel', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await openDetails(user);
    await screen.findByText('Settings');
    const pushed: SdrStatusChanged = {
      event: 'statusChanged',
      devices: [status({ temperature: { supported: true, valueC: 55 } })],
    };
    act(() => {
      (h.channels.get('sdr.status') as unknown as { onEvent: (event: { data: SdrStatusChanged }) => void }).onEvent({ data: pushed });
    });
    expect(await screen.findByText('55')).toBeInTheDocument();
  });
});

describe('SDR Manager: commands', () => {
  it('connects a free receiver, and disconnects an open one', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(CLOSED) });
    renderPage(h);
    const connect = await screen.findByRole('button', { name: 'Connect Simulated receiver' });
    // The list the station answers after the command: the receiver is open.
    h.api.getSdrDevices.mockResolvedValue(listOf(device()));
    await user.click(connect);
    expect(h.api.connectSdrDevice).toHaveBeenCalledWith(DEVICE_ID);
    await user.click(await screen.findByRole('button', { name: 'Disconnect Simulated receiver' }));
    expect(h.api.disconnectSdrDevice).toHaveBeenCalledWith(DEVICE_ID);
  });

  it('says why a connection was refused', async () => {
    const user = userEvent.setup();
    const h = harness({ list: listOf(CLOSED) });
    h.api.connectSdrDevice.mockRejectedValueOnce(refusal('sdr.device_busy', 'busy'));
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Connect Simulated receiver' }));
    expect(await screen.findByText('The receiver is open in another program.')).toBeInTheDocument();
  });

  it('tunes: only the changed field is sent', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await openDetails(user);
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
    await openDetails(user);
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
    await openDetails(user);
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
    await openDetails(user);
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
    await openDetails(user);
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
    await openDetails(user);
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
    await openDetails(user);
    expect(await screen.findByText('Settings are locked')).toBeInTheDocument();
    expect(screen.getAllByText(/goes-main/).length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: 'Disconnect Simulated receiver' })).toBeDisabled();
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
    await openDetails(user);
    expect(await screen.findByText('Receiving: only gain, AGC and Bias-T can change')).toBeInTheDocument();
    expect(screen.getByLabelText('Center frequency')).toBeDisabled();
    expect(screen.getByLabelText('Sample rate')).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Disconnect Simulated receiver' })).toBeDisabled();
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
    await openDetails(user);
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
    await openDetails(user);
    expect(await screen.findByLabelText('Sample rate')).toBeDisabled();
    expect(screen.getByLabelText('Center frequency')).toBeEnabled();
    expect(screen.getAllByText('This receiver cannot change this setting while it receives.').length).toBeGreaterThan(0);
  });
});

describe('SDR Manager: accessibility', () => {
  it('has no detectable violation with the detail open', async () => {
    const user = userEvent.setup();
    const { container } = renderPage(harness());
    await openDetails(user);
    await screen.findByLabelText('Center frequency');
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('SDR Manager: language', () => {
  it('renders in Brazilian Portuguese', async () => {
    const user = userEvent.setup();
    renderPage(harness(), 'pt-BR');
    await user.click(await screen.findByRole('button', { name: 'Detalhes de Simulated receiver' }));
    expect(await screen.findByText('Capacidades')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Aplicar' })).toBeInTheDocument();
    expect(screen.getByText('Temperatura')).toBeInTheDocument();
  });
});

// A type-only reference keeps the capabilities import honest if the fixture shape changes.
export type _Capabilities = SdrCapabilities;

describe('SDR Manager: permissions', () => {
  it('shows the devices without the operate controls to a user who cannot control the SDR, and with them to one who can', async () => {
    const h = harness({ list: listOf(CLOSED) });
    const view = render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['sdr.view'])}>
          <SdrManagerPage services={h.services} />
        </PermissionsProvider>
      </TestProviders>,
    );
    expect(await screen.findByText('Simulated receiver')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Details of Simulated receiver' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Connect Simulated receiver' })).toBeNull();
    expect(screen.queryByRole('button', { name: /Refresh/ })).toBeNull();
    view.unmount();
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['sdr.view', 'sdr.control'])}>
          <SdrManagerPage services={h.services} />
        </PermissionsProvider>
      </TestProviders>,
    );
    expect(await screen.findByRole('button', { name: 'Connect Simulated receiver' })).toBeInTheDocument();
  });
});
