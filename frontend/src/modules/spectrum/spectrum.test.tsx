// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import capabilitiesSample from '../../../../tests/data/api/sdr-capabilities.json';
import { ApiClientError } from '../../api/errors';
import type { SocketSubscriber, SpectrumSubscriber, SpectrumSubscription } from '../../api/socket';
import { decodeSpectrumFrame } from '../../api/spectrumFrame';
import type {
  QualityBandRequest,
  SdrCapabilitiesAnswer,
  SignalQualityInfo,
  SdrDevice,
  PipelineList,
  SatelliteList,
  SdrDeviceList,
  SdrDeviceStatus,
  SpectrumInfo,
} from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import { PermissionsProvider } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { encodeFrame, toneBins } from '../../test/spectrumFixtures';
import { SpectrumPage } from './SpectrumPage';
import { firstConfiguration, firstGain, nearestValue } from './firstConfig';
import type { NamedMarker } from './markers';
import type { SpectrumServices } from './services';

const DEVICE_ID = 'simulated:sn:demo';
const CAPABILITIES = capabilitiesSample as unknown as SdrCapabilitiesAnswer;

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
    configured: false,
    availability: { state: 'owned', lifecycle: 'connected', standardState: 'Available', reason: null, owner: null },
    capabilities: 'live',
    ...extra,
  };
}

function listOf(...devices: SdrDevice[]): SdrDeviceList {
  return { revision: 1, lastScan: '2026-11-15T12:00:00.000Z', scanIntervalSeconds: 3, devices, drivers: [] };
}

function status(frequencyHz: number | null, lifecycle = 'connected'): SdrDeviceStatus {
  return {
    device: DEVICE_ID,
    state: { lifecycle, standardState: 'Available', reason: null },
    settings: frequencyHz === null ? null : { frequencyHz, sampleRateSps: 2_400_000, bandwidthHz: null },
  };
}

const SPECTRUM: SpectrumInfo = {
  device: DEVICE_ID,
  config: {
    fftSize: 2048,
    window: 'hann',
    framesPerSecond: 15,
    averageMode: 'off',
    averageCount: 8,
    averageTimeConstantMs: 1000,
  },
  limits: {
    fftSizeMin: 16,
    fftSizeMax: 8192,
    maxFramesPerSecond: 30,
    windows: ['hann', 'hamming'],
    averageModes: ['off', 'block', 'exponential'],
    averageCountMin: 2,
    averageCountMax: 256,
    averageTimeConstantMinMs: 10,
    averageTimeConstantMaxMs: 60_000,
    widthMin: 16,
    widthMax: 8192,
    widthDefault: 1024,
  },
  format: { version: 2, floorDb: -120, stepDb: 0.5 },
  status: { running: true },
};

function qualityInfo(band: QualityBandRequest | null): SignalQualityInfo {
  return {
    device: DEVICE_ID,
    provenance: 'calculated',
    method: 'spectrum-band-snr',
    thresholds: {
      weakSnrDb: 3,
      usableSnrDb: 8,
      goodSnrDb: 15,
      occupiedMinSnrDb: 3,
      occupiedFraction: 0.99,
      noiseCutDb: 10,
      minBandBins: 3,
    },
    band,
    measurement: null,
  };
}

interface Harness {
  readonly services: SpectrumServices;
  readonly api: {
    [K in keyof SpectrumServices['api']]: ReturnType<typeof vi.fn<SpectrumServices['api'][K]>>;
  };
  /** The spectrum subscriptions asked for, newest last, with their watchers. */
  readonly spectrum: { subscription: SpectrumSubscription; watcher: SpectrumSubscriber; stop: ReturnType<typeof vi.fn> }[];
  /** The channel subscribers by channel name. */
  readonly channels: Map<string, SocketSubscriber<never>>;
}

const EMPTY_SATELLITES: SatelliteList = { revision: 'r', profiles: [], skipped: [], ignoredOverrides: [], selections: [], suggestion: null };

function harness(
  options: { list?: SdrDeviceList; status?: SdrDeviceStatus; spectrum?: SpectrumInfo; satellites?: SatelliteList; pipelines?: PipelineList } = {},
): Harness {
  const current = { status: options.status ?? status(137_500_000) };
  let config = (options.spectrum ?? SPECTRUM).config;
  let band: QualityBandRequest | null = null;
  const api = {
    getSatellites: vi.fn(() => Promise.resolve(options.satellites ?? EMPTY_SATELLITES)),
    getPipelines: vi.fn(() => Promise.resolve(options.pipelines ?? { instances: [] })),
    getSdrDevices: vi.fn(() => Promise.resolve(options.list ?? listOf(device()))),
    rescanSdrDevices: vi.fn(),
    getSdrCapabilities: vi.fn(() => Promise.resolve(CAPABILITIES)),
    probeSdrDevice: vi.fn(),
    getSdrDeviceStatus: vi.fn(() => Promise.resolve(current.status)),
    connectSdrDevice: vi.fn(() => Promise.resolve(status(null))),
    changeSdrSettings: vi.fn((_id: string, change: { frequencyHz?: number }) => {
      const next = status(change.frequencyHz ?? 137_500_000);
      current.status = next;
      return Promise.resolve(next);
    }),
    getSignalQuality: vi.fn(() => Promise.resolve(qualityInfo(band))),
    setQualityBand: vi.fn((_id: string, next: QualityBandRequest) => {
      band = next;
      return Promise.resolve(qualityInfo(next));
    }),
    clearQualityBand: vi.fn(() => {
      band = null;
      return Promise.resolve(qualityInfo(null));
    }),
    getSpectrum: vi.fn(() => Promise.resolve(options.spectrum ?? SPECTRUM)),
    changeSpectrum: vi.fn((_id: string, change: Partial<SpectrumInfo['config']>) => {
      // The receiver keeps what was changed: the next change builds on it.
      config = { ...config, ...change };
      return Promise.resolve({ ...SPECTRUM, config });
    }),
  } as unknown as Harness['api'];
  const spectrum: Harness['spectrum'] = [];
  const channels = new Map<string, SocketSubscriber<never>>();
  const services: SpectrumServices = {
    api,
    socket: {
      subscribe: ((channel: string, _accept: unknown, subscriber: SocketSubscriber<never>) => {
        channels.set(channel, subscriber);
        return () => {
          channels.delete(channel);
        };
      }),
      subscribeSpectrum: (subscription, watcher) => {
        const stop = vi.fn();
        spectrum.push({ subscription, watcher, stop });
        return stop;
      },
    },
  };
  return { services, api, spectrum, channels };
}

function renderPage(h: Harness, language?: 'en' | 'pt-BR', profileMarkers?: readonly NamedMarker[]) {
  return render(
    <TestProviders language={language}>
      <SpectrumPage services={h.services} {...(profileMarkers === undefined ? {} : { profileMarkers })} />
    </TestProviders>,
  );
}

/** Sends a frame to the newest subscription, as the socket client would. */
function sendFrame(h: Harness, spec: Parameters<typeof encodeFrame>[0]): void {
  const frame = decodeSpectrumFrame(encodeFrame(spec));
  const latest = h.spectrum.at(-1);
  if (frame === null || latest === undefined) throw new Error('no frame or no subscription');
  act(() => {
    latest.watcher.onFrame(frame);
  });
}

/** Opens a dialog of the analyzer by the name of its button and returns it. */
async function openDialog(name: string): Promise<HTMLElement> {
  fireEvent.click(await screen.findByRole('button', { name }));
  return screen.findByRole('dialog');
}

/** Opens a tab of the display dialog. */
async function openDisplayTab(tab: string, dialogName = 'Display', ): Promise<HTMLElement> {
  const dialog = await openDialog(dialogName);
  fireEvent.click(within(dialog).getByRole('tab', { name: tab }));
  return dialog;
}

beforeEach(() => {
  window.localStorage.clear();
  // The page reads the animation frames through the canvas; the tests do not draw.
  vi.stubGlobal('requestAnimationFrame', () => 1);
  vi.stubGlobal('cancelAnimationFrame', () => undefined);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('the Spectrum Analyzer screen', () => {
  it('says so when no receiver is detected and draws nothing', async () => {
    const h = harness({ list: listOf() });
    renderPage(h);
    expect(await screen.findByText('No receiver detected')).toBeInTheDocument();
    expect(h.spectrum).toHaveLength(0);
  });

  it('subscribes to the spectrum of the connected receiver and shows the plot, the readout and the controls', async () => {
    const h = harness();
    renderPage(h);
    expect(await screen.findByRole('img', { name: /Spectrum of Simulated receiver/ })).toBeInTheDocument();
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    expect(h.spectrum[0]?.subscription).toEqual({ device: DEVICE_ID, width: 1024 });
    // Demonstration data is always identified.
    expect(screen.getByText('Simulated: demonstration data')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Tune' })).toBeInTheDocument();
    // The options are in the dialogs, not under the plots.
    expect(screen.queryByLabelText('FFT size')).not.toBeInTheDocument();
    const dialog = await openDisplayTab('Analysis');
    expect(await within(dialog).findByLabelText('FFT size')).toHaveValue('2048');
    expect(within(dialog).getByLabelText('FFT window')).toHaveValue('hann');
    expect(within(dialog).getByLabelText('Update rate')).toHaveValue('15');
  });

  it('shows the center, span and peak of the latest frame in the readout, and no clipping for a weak signal', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'performance'] });
    const h = harness();
    renderPage(h);
    await vi.waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    sendFrame(h, { centerHz: 137_912_500, spanHz: 2_400_000, bins: toneBins(64, 20, -35), seq: 1 });
    act(() => {
      vi.advanceTimersByTime(600);
    });
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('137.912500 MHz')).toBeInTheDocument();
    expect(screen.getByText('2.400 MHz')).toBeInTheDocument();
    expect(screen.getByText('-35.0 dBFS')).toBeInTheDocument();
    expect(screen.queryByText('Close to full scale')).not.toBeInTheDocument();
  });

  it('flags a frame close to full scale and clears the flag when the level falls', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'performance'] });
    const h = harness();
    renderPage(h);
    await vi.waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    sendFrame(h, { bins: toneBins(64, 20, -1), seq: 1 });
    act(() => {
      vi.advanceTimersByTime(600);
    });
    expect(screen.getByText('Close to full scale')).toBeInTheDocument();
    expect(screen.getByText('Possible overload')).toBeInTheDocument();
    expect(screen.getByText(/lower the gain/)).toBeInTheDocument();
    sendFrame(h, { bins: toneBins(64, 20, -40), seq: 2 });
    act(() => {
      vi.advanceTimersByTime(600);
    });
    expect(screen.queryByText('Close to full scale')).not.toBeInTheDocument();
    expect(screen.queryByText('Possible overload')).not.toBeInTheDocument();
  });

  it('pauses by releasing the subscription, keeps the last frame and resumes with a new one', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    await user.click(await screen.findByRole('button', { name: 'Pause' }));
    expect(h.spectrum[0]?.stop).toHaveBeenCalledOnce();
    const resume = screen.getByRole('button', { name: 'Resume' });
    expect(screen.getAllByText('Paused').length).toBeGreaterThan(0);
    await user.click(resume);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(2);
    });
  });

  it('stops asking for frames while the tab is hidden and asks again when it is shown', async () => {
    const h = harness();
    renderPage(h);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    const state = vi.spyOn(document, 'visibilityState', 'get');
    state.mockReturnValue('hidden');
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(h.spectrum[0]?.stop).toHaveBeenCalledOnce();
    state.mockReturnValue('visible');
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(2);
    });
    state.mockRestore();
  });

  it('tunes through the SDR control API and follows the status it answers with', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    const input = await screen.findByRole('textbox');
    await user.clear(input);
    await user.type(input, '137.9125');
    await user.click(screen.getByRole('button', { name: 'Tune' }));
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { frequencyHz: 137_912_500 });
    });
    await waitFor(() => {
      expect(screen.getByText('137.912500 MHz')).toBeInTheDocument();
    });
  });

  it('does not tune to a frequency the receiver cannot reach', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    const input = await screen.findByRole('textbox');
    await user.clear(input);
    await user.type(input, '10000');
    expect(screen.getByText('The receiver cannot tune to this frequency.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tune' })).toBeDisabled();
  });

  it('shows the refusal when a pipeline owns the receiver, and does not offer to tune it', async () => {
    const owned = device({
      availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner: { pipeline: 'goes' } },
    });
    const h = harness({ list: listOf(owned), status: status(137_500_000, 'streaming') });
    renderPage(h);
    expect(await screen.findByText(/The reception goes is using this receiver/)).toBeInTheDocument();
    // No tuning on the screen: the frequency is shown, the plot cannot be dragged and the frequency scale tunes nothing.
    expect(screen.queryByRole('button', { name: 'Tune' })).not.toBeInTheDocument();
    expect(screen.getAllByText('137.500000 MHz').length).toBeGreaterThan(0);
    expect(screen.queryByTestId('frequency-strip')).not.toBeInTheDocument();
    const dialog = await openDialog('Receiver');
    expect(within(dialog).getByRole('button', { name: 'Tune' })).toBeDisabled();
    expect(within(dialog).getByRole('textbox')).toBeDisabled();
  });

  it('names the reception and its satellite, and takes the markers of that satellite', async () => {
    const owned = device({
      availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner: { pipeline: 'goes-19' } },
    });
    const satellites: SatelliteList = {
      ...EMPTY_SATELLITES,
      profiles: [
        {
          profile: { id: 'goes-19', name: 'GOES-19 (GOES-East)', synthetic: false },
          effectiveTransmissions: [{ id: 'hrit', frequencyHz: 137_600_000 }],
        },
      ],
    } as unknown as SatelliteList;
    const pipelines = {
      instances: [{ name: 'goes-19', source: DEVICE_ID, satellite: 'goes-19', state: { name: 'Running' } }],
    } as unknown as PipelineList;
    const h = harness({ list: listOf(owned), status: status(137_500_000, 'streaming'), satellites, pipelines });
    renderPage(h);
    expect(await screen.findByText('Reception goes-19: GOES-19 (GOES-East)')).toBeInTheDocument();
    expect((await screen.findAllByText(/GOES-19 \(GOES-East\) 137\.6000 MHz/)).length).toBeGreaterThan(0);
  });

  it('retunes when the plot is dragged or the frequency scale is clicked, with the receiver free', async () => {
    const h = harness();
    renderPage(h);
    const [area] = await screen.findAllByTestId('marker-area');
    if (area === undefined) throw new Error('no plot area');
    vi.spyOn(area, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 1000, height: 200, right: 1000, bottom: 200, x: 0, y: 0, toJSON: () => ({}) });
    // 136.3 to 138.7 MHz over 1000 pixels: 2400 Hz per pixel. Dragging 100 pixels to the right shows lower frequencies.
    await waitFor(() => {
      fireEvent.pointerDown(area, { clientX: 400, pointerId: 1 });
      fireEvent.pointerMove(area, { clientX: 450, pointerId: 1 });
      fireEvent.pointerMove(area, { clientX: 500, pointerId: 1 });
      fireEvent.pointerUp(area, { clientX: 500, pointerId: 1 });
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { frequencyHz: 137_260_000 });
    });
    // The click that ends the drag places no marker.
    fireEvent.click(area, { clientX: 500 });
    expect(screen.queryByRole('button', { name: /^Marker A/ })).not.toBeInTheDocument();

    const strip = screen.getByTestId('frequency-strip');
    vi.spyOn(strip, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 1000, height: 30, right: 1000, bottom: 30, x: 0, y: 0, toJSON: () => ({}) });
    fireEvent.click(strip, { clientX: 750 });
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(DEVICE_ID, { frequencyHz: expect.any(Number) as number });
    });
    expect(h.api.changeSdrSettings).toHaveBeenCalledTimes(2);
  });

  it('shows the error of a refused tune with its translated text', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.api.changeSdrSettings.mockRejectedValueOnce(
      new ApiClientError({
        kind: 'api',
        code: 'sdr.out_of_range',
        message: 'out of range',
        status: 400,
        errorClass: 'invalid_input',
        requestId: 'r1',
      }),
    );
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Tune' }));
    expect(await screen.findByText('The receiver does not accept this value.')).toBeInTheDocument();
    expect(screen.getByText('The receiver was not tuned')).toBeInTheDocument();
  });

  it('changes the FFT size, the window and the rate through the spectrum resource', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await openDisplayTab('Analysis');
    await user.selectOptions(await screen.findByLabelText('FFT size'), '4096');
    await waitFor(() => {
      expect(h.api.changeSpectrum).toHaveBeenCalledWith(DEVICE_ID, { fftSize: 4096 });
    });
    await waitFor(() => {
      expect(screen.getByLabelText('FFT size')).toHaveValue('4096');
    });
    await user.selectOptions(screen.getByLabelText('FFT window'), 'hamming');
    await waitFor(() => {
      expect(h.api.changeSpectrum).toHaveBeenCalledWith(DEVICE_ID, { window: 'hamming' });
    });
    await user.selectOptions(screen.getByLabelText('Update rate'), '30');
    await waitFor(() => {
      expect(h.api.changeSpectrum).toHaveBeenCalledWith(DEVICE_ID, { framesPerSecond: 30 });
    });
  });

  it('offers only the FFT sizes and rates the platform allows', async () => {
    const h = harness({
      spectrum: { ...SPECTRUM, limits: { ...SPECTRUM.limits, fftSizeMax: 1024, maxFramesPerSecond: 10 } },
    });
    renderPage(h);
    await openDisplayTab('Analysis');
    const sizes = within(await screen.findByLabelText('FFT size'));
    expect(sizes.getAllByRole('option').map((option) => option.getAttribute('value'))).toEqual([
      '16', '32', '64', '128', '256', '512', '1024', '2048',
    ]);
    const rates = within(screen.getByLabelText('Update rate'));
    // The configured 15 per second stays selectable although the limit is lower: it is the value in force.
    expect(rates.getAllByRole('option').map((option) => option.getAttribute('value'))).toEqual(['1', '2', '5', '10', '15']);
  });

  it('changes the display scale locally, without a request, and keeps it in this browser', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await openDialog('Display');
    await user.selectOptions(await screen.findByLabelText('Reference level'), '-30');
    await user.selectOptions(screen.getByLabelText('Range'), '60');
    expect(screen.getByLabelText('Reference level')).toHaveValue('-30');
    expect(screen.getByLabelText('Range')).toHaveValue('60');
    expect(h.api.changeSpectrum).not.toHaveBeenCalled();
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
    const stored = JSON.parse(window.localStorage.getItem('swr.spectrum.display.v1') ?? '{}') as { scale?: unknown; scaleChosen?: unknown };
    expect(stored.scale).toEqual({ referenceDb: -30, rangeDb: 60 });
    expect(stored.scaleChosen).toBe(true);
  });

  it('moves the scale with the level axis and fits it to the signal on request', async () => {
    const h = harness();
    renderPage(h);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    const axis = await screen.findByRole('slider', { name: /Level scale/ });
    // The first frame fits the scale once (nothing was chosen): noise -70 dBFS, tone -40 dBFS.
    sendFrame(h, { bins: toneBins(64, 20, -40).map((value) => Math.max(value, 100)), noiseFloorDb: -70 });
    await waitFor(() => {
      expect(axis).toHaveAttribute('aria-valuenow', '-30');
    });
    fireEvent.keyDown(axis, { key: 'ArrowUp' });
    expect(axis).toHaveAttribute('aria-valuenow', '-25');
    fireEvent.keyDown(axis, { key: 'PageDown' });
    expect(axis).toHaveAttribute('aria-valuetext', '-25 dBFS at the top, 70 dB range');
    const fit = screen.getByRole('button', { name: 'Auto scale' });
    await waitFor(() => {
      expect(fit).toBeEnabled();
    });
    fireEvent.click(fit);
    expect(axis).toHaveAttribute('aria-valuenow', '-30');
  });

  it('smooths the trace, colors the plot and sets the waterfall from the display dialog', async () => {
    const user = userEvent.setup();
    renderPage(harness());
    const dialog = await openDialog('Display');
    expect(within(dialog).getByLabelText('Smoothing')).toHaveValue('medium');
    await user.selectOptions(within(dialog).getByLabelText('Smoothing'), 'off');
    expect(within(dialog).getByLabelText('Colors')).toHaveValue('receiver');
    await user.selectOptions(within(dialog).getByLabelText('Colors'), 'custom');
    expect(within(dialog).getByLabelText('Trace')).toHaveValue('#eef3ff');
    const stored = JSON.parse(window.localStorage.getItem('swr.spectrum.display.v1') ?? '{}') as { smoothing?: unknown; palette?: unknown };
    expect(stored.smoothing).toEqual({ attackMs: 0, decayMs: 0 });
    expect(stored.palette).toBe('custom');
  });

  it('shows the refusal of the spectrum subscription with its translated text', async () => {
    const h = harness();
    renderPage(h);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'performance'] });
    act(() => {
      h.spectrum[0]?.watcher.onError?.({
        code: 'dsp.spectrum_limit',
        class: 'resource_limit_exceeded',
        message: 'limit',
        requestId: null,
      } as never);
    });
    expect(await screen.findByText('The spectrum could not be started')).toBeInTheDocument();
    expect(screen.getByText(/already computing the spectrum of as many receivers/)).toBeInTheDocument();
  });
});

describe('a receiver that is not ready', () => {
  it('offers to connect a receiver that is not open and connects it on request', async () => {
    const user = userEvent.setup();
    const closed = device({
      availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
    });
    const h = harness({ list: listOf(closed) });
    renderPage(h);
    expect(await screen.findByText('The receiver is not connected')).toBeInTheDocument();
    expect(h.spectrum).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: 'Connect' }));
    await waitFor(() => {
      expect(h.api.connectSdrDevice).toHaveBeenCalledWith(DEVICE_ID);
    });
  });

  it('says why a connection was refused', async () => {
    const user = userEvent.setup();
    const closed = device({
      availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
    });
    const h = harness({ list: listOf(closed) });
    h.api.connectSdrDevice.mockRejectedValueOnce(
      new ApiClientError({ kind: 'api', code: 'sdr.device_busy', message: 'busy', status: 409, errorClass: 'conflict', requestId: 'r' }),
    );
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('The receiver is open in another program.')).toBeInTheDocument();
  });

  it('asks for a first configuration of an open receiver that was never configured', async () => {
    const user = userEvent.setup();
    const h = harness({ status: status(null) });
    renderPage(h);
    expect(await screen.findByText('First configuration')).toBeInTheDocument();
    expect(h.spectrum).toHaveLength(0);
    await user.click(await screen.findByRole('button', { name: 'Start' }));
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, {
        frequencyHz: 137_500_000,
        sampleRateSps: 2_400_000,
        gain: { overallDb: 20 },
      });
    });
  });
});

describe('the first configuration', () => {
  const caps = CAPABILITIES.capabilities;

  it('picks the value of a list or a range closest to the target', () => {
    expect(nearestValue({ kind: 'list', values: [250_000, 1_024_000, 2_048_000, 3_200_000] }, 2_400_000)).toBe(2_048_000);
    expect(nearestValue({ kind: 'ranges', ranges: [{ min: 225_001, max: 300_000, step: null }, { min: 900_001, max: 3_200_000, step: null }] }, 2_400_000)).toBe(2_400_000);
    expect(nearestValue({ kind: 'ranges', ranges: [{ min: 0, max: 45, step: 0.5 }] }, 20.2)).toBe(20);
    expect(nearestValue({ kind: 'list', values: [] }, 1)).toBeNull();
  });

  it('chooses an overall gain, else a preset, else the lowest of every stage', () => {
    if (caps === null) throw new Error('sample without capabilities');
    expect(firstGain(caps)).toEqual({ overallDb: 20 });
    expect(firstGain({ ...caps, gain: { ...caps.gain, overall: null } })).toEqual({ preset: 'linearity', index: 0 });
    expect(firstGain({ ...caps, gain: { ...caps.gain, overall: null, presets: [] } })).toEqual({
      stages: [
        { stage: 'lna', db: 0 },
        { stage: 'vga', index: 0 },
      ],
    });
    expect(firstGain({ ...caps, gain: { stages: [], overall: null, presets: [] } })).toBeNull();
  });

  it('builds the request with the operator frequency and the nearest sample rate', () => {
    if (caps === null) throw new Error('sample without capabilities');
    expect(firstConfiguration(caps, 137_500_000)).toEqual({
      frequencyHz: 137_500_000,
      sampleRateSps: 2_400_000,
      gain: { overallDb: 20 },
    });
  });
});

describe('the waterfall', () => {
  const bins = [10, 20, 30, 40];

  async function rendered(language?: 'en' | 'pt-BR') {
    const h = harness();
    renderPage(h, language);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    return h;
  }

  it('shares the one subscription of the spectrum and takes every frame as a row', async () => {
    const h = await rendered();
    expect(await screen.findByRole('img', { name: /Waterfall of Simulated receiver/ })).toBeInTheDocument();
    expect(h.spectrum).toHaveLength(1);
    for (let i = 0; i < 6; i += 1) sendFrame(h, { bins, captureMicros: 1_700_000_000_000_000 + i * 100_000 });
    const dialog = await openDisplayTab('Waterfall');
    expect(await within(dialog).findByText('6 of 2,048 rows')).toBeInTheDocument();
    expect(h.spectrum).toHaveLength(1);
  });

  it('keeps the history while paused and continues it on resume; clearing empties it', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    sendFrame(h, { bins, captureMicros: 1_700_000_000_000_000 });
    await user.click(await screen.findByRole('button', { name: 'Pause' }));
    await user.click(screen.getByRole('button', { name: 'Resume' }));
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(2);
    });
    sendFrame(h, { bins, captureMicros: 1_700_000_001_000_000 });
    const dialog = await openDisplayTab('Waterfall');
    expect(await within(dialog).findByText('2 of 2,048 rows')).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Clear history' }));
    expect(await within(dialog).findByText('0 of 2,048 rows')).toBeInTheDocument();
  });

  it('adds rows at the chosen rate', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    const dialog = await openDisplayTab('Waterfall');
    const rate = within(dialog).getByLabelText('Rows per second');
    expect(rate).toHaveValue('0');
    await user.selectOptions(rate, '5');
    // Frames 100 ms apart at 5 rows per second: one in two becomes a row.
    for (let i = 0; i < 6; i += 1) sendFrame(h, { bins, captureMicros: 1_700_000_000_000_000 + i * 100_000 });
    expect(await within(dialog).findByText('3 of 2,048 rows')).toBeInTheDocument();
  });

  it('offers the color map, the level range with a valid order and the line height, and a zoom for both plots', async () => {
    const user = userEvent.setup();
    await rendered();
    expect(screen.queryByLabelText('Zoom position')).not.toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText('Zoom'), '4');
    expect(screen.getByLabelText('Zoom position')).toBeEnabled();
    const dialog = await openDisplayTab('Waterfall');
    expect(within(dialog).getByLabelText('Color map')).toHaveValue('receiver');
    await user.selectOptions(within(dialog).getByLabelText('Color map'), 'grayscale');
    expect(within(dialog).getByLabelText('Color map')).toHaveValue('grayscale');
    await user.selectOptions(within(dialog).getByLabelText('Highest level (last color)'), '-95');
    // The lowest level was -90: the range is kept at least 10 dB wide.
    expect(within(dialog).getByLabelText('Lowest level (first color)')).toHaveValue('-105');
    await user.selectOptions(within(dialog).getByLabelText('Lowest level (first color)'), '-60');
    expect(within(dialog).getByLabelText('Highest level (last color)')).toHaveValue('-50');
    await user.selectOptions(within(dialog).getByLabelText('Line height'), '2');
    expect(within(dialog).getByLabelText('Line height')).toHaveValue('2');
    await user.click(within(dialog).getByRole('switch', { name: /Follow the spectrum scale/ }));
    expect(within(dialog).getByLabelText('Highest level (last color)')).toBeDisabled();
  });

  it('shows the waterfall in Brazilian Portuguese', async () => {
    await rendered('pt-BR');
    expect(await screen.findByRole('img', { name: /Cascata de Simulated receiver/ })).toBeInTheDocument();
    const dialog = await openDisplayTab('Cascata', 'Exibição');
    expect(within(dialog).getByLabelText('Mapa de cores')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Limpar histórico' })).toBeInTheDocument();
  });
});

describe('languages and accessibility', () => {
  it('has a translation of every text in both languages', () => {
    const english = [...CATALOGS.en.keys()].filter((key) => key.startsWith('spectrum.'));
    const portuguese = [...CATALOGS['pt-BR'].keys()].filter((key) => key.startsWith('spectrum.'));
    expect(english.length).toBeGreaterThan(40);
    expect(portuguese).toEqual(english);
  });

  it('shows the screen in Brazilian Portuguese', async () => {
    const h = harness();
    renderPage(h, 'pt-BR');
    expect(await screen.findByRole('button', { name: 'Sintonizar' })).toBeInTheDocument();
    expect(screen.getByText('Simulado: dados de demonstração')).toBeInTheDocument();
    await openDisplayTab('Análise', 'Exibição');
    expect(await screen.findByLabelText('Tamanho da FFT')).toBeInTheDocument();
    expect(within(screen.getByRole('dialog')).getByRole('button', { name: 'Fechar' })).toBeInTheDocument();
  });

  it('has no accessibility violations in either theme', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const { container, unmount } = renderPage(harness());
      await screen.findByRole('button', { name: 'Tune' });
      expect(await accessibilityViolations(container), theme).toEqual([]);
      const dialog = await openDialog('Display');
      expect(await accessibilityViolations(dialog), `${theme} display dialog`).toEqual([]);
      fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
      const receiver = await openDialog('Receiver');
      expect(await accessibilityViolations(receiver), `${theme} receiver dialog`).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the averaging', () => {
  async function rendered(spectrum?: SpectrumInfo) {
    const h = harness(spectrum === undefined ? {} : { spectrum });
    renderPage(h);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    await openDisplayTab('Analysis');
    return h;
  }

  it('offers the mode and shows the parameter of the mode in force', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    const mode = await screen.findByLabelText('Averaging');
    expect(mode).toHaveValue('off');
    expect(screen.queryByLabelText('Spectra per block')).not.toBeInTheDocument();
    await user.selectOptions(mode, 'block');
    await waitFor(() => {
      expect(h.api.changeSpectrum).toHaveBeenCalledWith(DEVICE_ID, { averageMode: 'block' });
    });
    const count = await screen.findByLabelText('Spectra per block');
    expect(count).toHaveValue('8');
    await user.selectOptions(count, '32');
    await waitFor(() => {
      expect(h.api.changeSpectrum).toHaveBeenCalledWith(DEVICE_ID, { averageCount: 32 });
    });
    expect(await screen.findByText('Average of 32 spectra')).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText('Averaging'), 'exponential');
    expect(await screen.findByLabelText('Time constant')).toHaveValue('1000');
  });

  it('shows the noise floor the receiver estimated with the frame', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const h = await rendered();
    expect(screen.getByText('Noise floor estimate: waiting for a frame')).toBeInTheDocument();
    sendFrame(h, { bins: toneBins(100, 40, -30), noiseFloorDb: -81.25 });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    expect(screen.getByText(/Noise floor estimate: -81\.3 dBFS|Noise floor estimate: -81\.2 dBFS/)).toBeInTheDocument();
  });

  it('shows the refusal of a value and keeps the controls', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.api.changeSpectrum.mockRejectedValueOnce(
      new ApiClientError({
        kind: 'api',
        code: 'dsp.invalid_parameter',
        message: 'out of range',
        status: 400,
        errorClass: 'invalid_input',
        requestId: 'r2',
      }),
    );
    renderPage(h);
    await openDisplayTab('Analysis');
    await user.selectOptions(await screen.findByLabelText('Averaging'), 'block');
    expect(await screen.findByText('Averaging was not changed')).toBeInTheDocument();
    expect(screen.getByLabelText('Averaging')).toHaveValue('off');
  });
});

describe('the signal quality', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  const PROFILE: readonly NamedMarker[] = [{ name: 'Example downlink', frequencyHz: 137_912_500 }];
  const MEASURED = {
    version: 3,
    bins: toneBins(100, 50, -30),
    quality: {
      level: 3,
      bandCenterHz: 137_912_500,
      bandwidthHz: 100_097.7,
      channelPowerDbfs: -30.25,
      noisePowerDbfs: -52.75,
      noiseDensityDbfsHz: -102.5,
      snrDb: 22.5,
      occupiedBandwidthHz: 83_000,
    },
  } as const;

  async function rendered(language?: 'en' | 'pt-BR') {
    const h = harness();
    renderPage(h, language, PROFILE);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    await screen.findByRole('button', { name: language === 'pt-BR' ? 'Medir esta faixa' : 'Measure this band' });
    return h;
  }
  const settle = () =>
    act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 600));
    });

  it('says what it is and what it is not, lists the thresholds and asks for markers before it measures', async () => {
    const h = await rendered();
    expect(screen.getByText('Calculated estimate')).toBeInTheDocument();
    expect(screen.getByText(/they do not say whether a decoder will lock/)).toBeInTheDocument();
    expect(screen.getByText('Place markers A and B on the spectrum to measure the band between them.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Measure this band' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Stop measuring' })).toBeDisabled();
    expect(await screen.findByText(/weak from 3 dB, usable from 8 dB and good from 15 dB of SNR/)).toBeInTheDocument();
    expect(h.api.setQualityBand).not.toHaveBeenCalled();
  });

  it('selects the band around the profile downlink with the width chosen, then shows the measurement the frames carry', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    await user.selectOptions(screen.getByLabelText('Band'), 'profile:0');
    expect(screen.getByLabelText('Width (kHz)')).toHaveValue('100');
    await user.click(screen.getByRole('button', { name: 'Measure this band' }));
    await waitFor(() => {
      expect(h.api.setQualityBand).toHaveBeenCalledWith(DEVICE_ID, { centerHz: 137_912_500, bandwidthHz: 100_000 });
    });
    expect(await screen.findByText('Measuring 137.9125 MHz, 100.0 kHz wide.')).toBeInTheDocument();
    sendFrame(h, MEASURED);
    await settle();
    const values = screen.getByLabelText('Signal quality of the band');
    expect(within(values).getByText('Good')).toBeInTheDocument();
    expect(within(values).getByText('22.5 dB')).toBeInTheDocument();
    expect(within(values).getByText('-30.3 dBFS')).toBeInTheDocument();
    expect(within(values).getByText('-52.8 dBFS')).toBeInTheDocument();
    expect(within(values).getByText('-102.5 dBFS/Hz')).toBeInTheDocument();
    expect(within(values).getByText('83.0 kHz')).toBeInTheDocument();
    expect(screen.getByText(/Measured band: 137\.9125 MHz, 100\.1 kHz wide/)).toBeInTheDocument();
  });

  it('takes the band between the two markers once they are apart', async () => {
    window.localStorage.setItem(
      'swr.spectrum.markers',
      JSON.stringify([
        { id: 'A', frequencyHz: 137_480_000 },
        { id: 'B', frequencyHz: 137_520_000 },
      ]),
    );
    const user = userEvent.setup();
    const h = await rendered();
    expect(screen.queryByText('Place markers A and B on the spectrum to measure the band between them.')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Measure this band' }));
    await waitFor(() => {
      expect(h.api.setQualityBand).toHaveBeenCalledWith(DEVICE_ID, { centerHz: 137_500_000, bandwidthHz: 40_000 });
    });
  });

  it('refuses a width outside the limits and reads a center typed with a comma', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    await user.selectOptions(screen.getByLabelText('Band'), 'custom');
    expect(screen.getByRole('button', { name: 'Measure this band' })).toBeDisabled();
    await user.type(screen.getByLabelText('Center frequency (MHz)'), '137,5');
    expect(screen.getByRole('button', { name: 'Measure this band' })).toBeEnabled();
    const width = screen.getByLabelText('Width (kHz)');
    await user.clear(width);
    await user.type(width, '0.5');
    expect(await screen.findByText('Enter a width from 1 to 20000 kHz.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Measure this band' })).toBeDisabled();
    await user.clear(width);
    await user.type(width, '25');
    await user.click(screen.getByRole('button', { name: 'Measure this band' }));
    await waitFor(() => {
      expect(h.api.setQualityBand).toHaveBeenCalledWith(DEVICE_ID, { centerHz: 137_500_000, bandwidthHz: 25_000 });
    });
  });

  it('says so when the band cannot be measured, and stops measuring on request', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    await user.selectOptions(screen.getByLabelText('Band'), 'profile:0');
    await user.click(screen.getByRole('button', { name: 'Measure this band' }));
    await screen.findByText(/Measuring 137\.9125 MHz/);
    sendFrame(h, { version: 3, bins: toneBins(100, 50, -30) });
    await settle();
    expect(screen.getByText(/cannot be measured: it lies outside the span/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Stop measuring' }));
    await waitFor(() => {
      expect(h.api.clearQualityBand).toHaveBeenCalledWith(DEVICE_ID);
    });
    await waitFor(() => {
      expect(screen.queryByText(/Measuring 137/)).not.toBeInTheDocument();
    });
  });

  it('shows the refusal of the band and keeps the form', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.api.setQualityBand.mockRejectedValueOnce(
      new ApiClientError({
        kind: 'api',
        code: 'dsp.invalid_parameter',
        message: 'bad band',
        status: 400,
        errorClass: 'invalid_input',
        requestId: 'r3',
      }),
    );
    renderPage(h, undefined, PROFILE);
    await user.selectOptions(await screen.findByLabelText('Band'), 'profile:0');
    await user.click(screen.getByRole('button', { name: 'Measure this band' }));
    expect(await screen.findByText('The band was not changed')).toBeInTheDocument();
    expect(screen.getByLabelText('Band')).toHaveValue('profile:0');
  });

  it('is shown in Brazilian Portuguese', async () => {
    await rendered('pt-BR');
    expect(screen.getByText('Estimativa calculada')).toBeInTheDocument();
    expect(screen.getByText('Qualidade do sinal')).toBeInTheDocument();
  });
});

describe('the peak hold', () => {
  async function rendered() {
    const h = harness();
    renderPage(h);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    return h;
  }

  it('is off until switched on, then lists the peaks of the frames and resets on request', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    await openDisplayTab('Peak hold');
    const toggle = await screen.findByRole('switch', { name: /Show peak hold/ });
    expect(toggle).not.toBeChecked();
    sendFrame(h, { bins: toneBins(100, 40, -30) });
    await user.click(toggle);
    expect(toggle).toBeChecked();
    expect(screen.getByText('No peak stands out from the noise yet.')).toBeInTheDocument();
    sendFrame(h, { bins: toneBins(100, 40, -30), captureMicros: 1_700_000_000_100_000 });
    sendFrame(h, { bins: toneBins(100, 70, -45), captureMicros: 1_700_000_000_200_000 });
    const table = await screen.findByRole('table', { name: /Strongest peaks/ });
    const rows = within(table).getAllByRole('row');
    expect(rows).toHaveLength(3);
    expect(within(rows[1] as HTMLElement).getByText('-30.0 dBFS')).toBeInTheDocument();
    expect(within(rows[2] as HTMLElement).getByText('-45.0 dBFS')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(screen.queryByRole('table', { name: /Strongest peaks/ })).not.toBeInTheDocument();
    await user.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(screen.queryByText('No peak stands out from the noise yet.')).not.toBeInTheDocument();
  });
});

describe('the markers', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  async function rendered(language?: 'en' | 'pt-BR', profile?: readonly NamedMarker[]) {
    const h = harness();
    renderPage(h, language, profile);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    await screen.findByRole('button', { name: language === 'pt-BR' ? 'Colocar marcador no centro' : 'Place marker at center' });
    return h;
  }
  const settle = () =>
    act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 300));
    });

  it('reads frequency and level at the markers and the delta between them', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    expect(screen.getByText('No markers placed.')).toBeInTheDocument();
    sendFrame(h, { bins: toneBins(100, 50, -30) });
    await user.click(screen.getByRole('button', { name: 'Place marker at center' }));
    const table = await screen.findByRole('table', { name: 'Markers' });
    expect(within(table).getByText('137.500000 MHz')).toBeInTheDocument();
    await waitFor(() => {
      expect(within(table).getByText('-30.0 dBFS')).toBeInTheDocument();
    });
    await user.click(screen.getByRole('button', { name: 'Strongest peak for marker A' }));
    await user.click(screen.getByRole('button', { name: 'Place marker at center' }));
    await user.click(screen.getByRole('button', { name: 'Strongest peak for marker B' }));
    // A single tone: both markers sit on it, so the delta is zero.
    await waitFor(() => {
      expect(within(table).getByText('Delta (B minus A)')).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: 'Place marker at center' })).toBeDisabled();
  });

  it('moves a marker to the strongest, next and previous peak, and says when none stands out', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    const bins = toneBins(100, 50, -30);
    bins[70] = bins[50] ?? 0;
    bins[20] = (bins[50] ?? 0) - 20;
    sendFrame(h, { bins });
    await user.click(screen.getByRole('button', { name: 'Place marker at center' }));
    await user.click(screen.getByRole('button', { name: 'Next peak of marker A' }));
    expect(await screen.findByText('137.980000 MHz')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Next peak of marker A' }));
    expect(screen.getByText('No peak stands out from the noise in that direction.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Previous peak of marker A' }));
    expect(within(screen.getByRole('table', { name: 'Markers' })).getByText('137.500000 MHz')).toBeInTheDocument();
  });

  it('places a marker with a click on either view, moves it with the keys and removes it', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    sendFrame(h, { bins: toneBins(100, 50, -30) });
    await settle();
    const areas = screen.getAllByTestId('marker-area');
    expect(areas).toHaveLength(2);
    for (const area of areas) {
      vi.spyOn(area, 'getBoundingClientRect').mockReturnValue({ left: 0, width: 1000, right: 1000, top: 0, bottom: 100, height: 100, x: 0, y: 0, toJSON: () => ({}) });
    }
    fireEvent.click(areas[1] as HTMLElement, { clientX: 500 });
    const table = await screen.findByRole('table', { name: 'Markers' });
    expect(within(table).getByText('137.500000 MHz')).toBeInTheDocument();
    const handles = await screen.findAllByRole('button', { name: /^Marker A at 137\.500000 MHz/ });
    expect(handles).toHaveLength(2);
    (handles[0] as HTMLElement).focus();
    await user.keyboard('{ArrowRight}');
    expect(await screen.findByText('137.524000 MHz')).toBeInTheDocument();
    await user.keyboard('{Delete}');
    expect(screen.getByText('No markers placed.')).toBeInTheDocument();
  });

  it('keeps the markers in this browser', async () => {
    const user = userEvent.setup();
    const h = await rendered();
    sendFrame(h, { bins: toneBins(100, 50, -30) });
    await user.click(screen.getByRole('button', { name: 'Place marker at center' }));
    await screen.findByRole('table', { name: 'Markers' });
    expect(window.localStorage.getItem('swr.spectrum.markers')).toContain('137500000');
  });

  it('shows a profile marker only when a profile gives one', async () => {
    const without = await rendered();
    sendFrame(without, { bins: toneBins(100, 50, -30) });
    expect(screen.queryByText('Profile markers', { exact: false })).not.toBeInTheDocument();
  });

  it('lists a named profile marker with its frequency and level', async () => {
    const h = await rendered('en', [{ name: 'NOAA 19', frequencyHz: 137_500_000 }]);
    sendFrame(h, { bins: toneBins(100, 50, -30) });
    const table = await screen.findByRole('table', { name: /Profile markers/ });
    expect(within(table).getByText('NOAA 19')).toBeInTheDocument();
    expect(within(table).getByText('137.500000 MHz')).toBeInTheDocument();
    await waitFor(() => {
      expect(within(table).getByText('-30.0 dBFS')).toBeInTheDocument();
    });
  });

  it('takes the profile markers from the profile selected in the Satellite Manager', async () => {
    const view = {
      profile: { id: 'demo', name: 'Demo Sat' },
      effectiveTransmissions: [{ id: 'main', frequencyHz: 137_500_000, profileFrequencyHz: 137_500_000, overridden: false }],
      suggested: false,
      selectedBy: ['default'],
    };
    const satellites = {
      ...EMPTY_SATELLITES,
      profiles: [view],
      selections: [{ pipelineId: 'default', profileId: 'demo', source: 'configured', status: 'active', staleProfileId: null }],
    } as unknown as SatelliteList;
    const h = harness({ satellites });
    renderPage(h);
    await waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    sendFrame(h, { bins: toneBins(100, 50, -30) });
    const table = await screen.findByRole('table', { name: /Profile markers/ });
    expect(within(table).getByText('Demo Sat')).toBeInTheDocument();
  });

  it('is available in Brazilian Portuguese', async () => {
    const user = userEvent.setup();
    const h = await rendered('pt-BR');
    sendFrame(h, { bins: toneBins(100, 50, -30) });
    await user.click(screen.getByRole('button', { name: 'Colocar marcador no centro' }));
    expect(await screen.findByRole('table', { name: 'Marcadores' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Próximo pico do marcador A' })).toBeInTheDocument();
  });
});

describe('the gain panel', () => {
  const OVERALL = { overallDb: 20 };

  function gainStatus(gain: NonNullable<NonNullable<SdrDeviceStatus['settings']>['gain']> = OVERALL, agc: string | null = null): SdrDeviceStatus {
    const base = status(137_500_000);
    return { ...base, settings: { ...(base.settings ?? { frequencyHz: 0, sampleRateSps: 0, bandwidthHz: null }), gain, agc: { mode: agc } } };
  }

  /** A harness whose capabilities are the sample with `change` applied. */
  function withCapabilities(
    change: (caps: NonNullable<SdrCapabilitiesAnswer['capabilities']>) => void,
    options: Parameters<typeof harness>[0] = {},
  ): Harness {
    const h = harness({ status: gainStatus(), ...options });
    const caps = structuredClone(CAPABILITIES);
    if (caps.capabilities !== null) change(caps.capabilities);
    h.api.getSdrCapabilities.mockResolvedValue(caps);
    return h;
  }

  it('generates the controls from the capabilities and shows the values the device reports', async () => {
    const h = harness({ status: gainStatus({ overallDb: 20 }, 'auto') });
    renderPage(h);
    await openDialog('Receiver');
    expect(await screen.findByText('Gain')).toBeInTheDocument();
    expect(await screen.findByRole('slider', { name: 'Overall gain' })).toHaveValue('20');
    expect(screen.getByLabelText('Gain control')).toHaveValue('overall');
    expect(screen.getByRole('switch', { name: 'Automatic gain control' })).toBeChecked();
    expect(screen.getByText(/The AGC is on/)).toBeInTheDocument();
  });

  it('offers the stages and the presets of the device', async () => {
    const h = harness({
      status: gainStatus({ stages: [{ stage: 'lna', db: 10, index: null }, { stage: 'vga', db: null, index: 5 }] }),
    });
    const { unmount } = renderPage(h);
    await openDialog('Receiver');
    expect(await screen.findByRole('slider', { name: 'Gain of stage lna' })).toHaveValue('10');
    expect(screen.getByRole('slider', { name: 'Gain of stage vga' })).toHaveValue('5');
    unmount();
    const preset = harness({ status: gainStatus({ preset: 'linearity', index: 4 }) });
    renderPage(preset);
    await openDialog('Receiver');
    expect(await screen.findAllByLabelText('Gain preset')).not.toHaveLength(0);
  });

  it('sends one command after the control rests and reads the value back from the answer', async () => {
    const h = harness({ status: gainStatus() });
    h.api.changeSdrSettings.mockImplementation((_id, change) => Promise.resolve(gainStatus(change.gain as { overallDb: number })));
    renderPage(h);
    await openDialog('Receiver');
    const slider = await screen.findByRole('slider', { name: 'Overall gain' });
    fireEvent.change(slider, { target: { value: '25' } });
    fireEvent.change(slider, { target: { value: '30' } });
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledTimes(1);
    });
    expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { gain: { overallDb: 30 } });
    await waitFor(() => {
      expect(screen.getByRole('slider', { name: 'Overall gain' })).toHaveValue('30');
    });
  });

  it('sends the AGC mode of the capabilities and null to turn it off', async () => {
    const user = userEvent.setup();
    const h = harness({ status: gainStatus() });
    h.api.changeSdrSettings.mockImplementation((_id, change) => Promise.resolve(gainStatus(OVERALL, change.agc?.mode ?? null)));
    renderPage(h);
    await openDialog('Receiver');
    const agc = await screen.findByRole('switch', { name: 'Automatic gain control' });
    await user.click(agc);
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(DEVICE_ID, { agc: { mode: 'auto' } });
    });
    await waitFor(() => {
      expect(screen.getByRole('switch', { name: 'Automatic gain control' })).toBeChecked();
    });
    await user.click(screen.getByRole('switch', { name: 'Automatic gain control' }));
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(DEVICE_ID, { agc: { mode: null } });
    });
  });

  it('shows the refusal of a device a running pipeline owns and keeps the value in force', async () => {
    const h = harness({ status: gainStatus() });
    h.api.changeSdrSettings.mockRejectedValue(
      new ApiClientError({
        kind: 'api',
        code: 'api.device_owned_by_pipeline',
        message: 'owned',
        status: 409,
        errorClass: 'conflict',
        requestId: 'r9',
      }),
    );
    renderPage(h);
    await openDialog('Receiver');
    fireEvent.change(await screen.findByRole('slider', { name: 'Overall gain' }), { target: { value: '35' } });
    expect(await screen.findByText('The gain was not changed')).toBeInTheDocument();
    expect(screen.getByText(/A running pipeline is using this receiver/)).toBeInTheDocument();
  });

  it('disables the controls of a receiver a pipeline owns and says why', async () => {
    const owned = device({
      availability: {
        state: 'owned',
        lifecycle: 'streaming',
        standardState: 'Running',
        reason: null,
        owner: { pipeline: 'goes-hrit', instance: 'goes-hrit' },
      } as unknown as SdrDevice['availability'],
    });
    const h = harness({ list: listOf(owned), status: gainStatus() });
    renderPage(h);
    await openDialog('Receiver');
    expect(await screen.findByText(/The reception goes-hrit is using this receiver, and its gain cannot be changed/)).toBeInTheDocument();
    expect(await screen.findByRole('slider', { name: 'Overall gain' })).toBeDisabled();
  });

  it('lets the gain change while a reception receives when the device allows it, and keeps the frequency locked', async () => {
    const owned = device({
      availability: {
        state: 'owned',
        lifecycle: 'streaming',
        standardState: 'Running',
        reason: null,
        owner: { pipeline: 'goes-hrit', liveSettings: ['gain', 'agc'] },
      },
    });
    const h = harness({ list: listOf(owned), status: gainStatus() });
    h.api.changeSdrSettings.mockImplementation((_id, change) => Promise.resolve(gainStatus(change.gain as { overallDb: number })));
    renderPage(h);
    expect(await screen.findByText(/The gain can be changed in Receiver/)).toBeInTheDocument();
    const dialog = await openDialog('Receiver');
    expect(within(dialog).getByText(/a gain change applies at once, while it receives/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Tune' })).toBeDisabled();
    const slider = await within(dialog).findByRole('slider', { name: 'Overall gain' });
    expect(slider).toBeEnabled();
    fireEvent.change(slider, { target: { value: '30' } });
    await waitFor(() => {
      expect(h.api.changeSdrSettings).toHaveBeenCalledWith(DEVICE_ID, { gain: { overallDb: 30 } });
    });
  });

  it('disables the controls of a receiver that takes no gain change while streaming', async () => {
    const h = withCapabilities((caps) => {
      caps.streamingChanges.gain = false;
      caps.streamingChanges.agc = false;
    });
    renderPage(h);
    await openDialog('Receiver');
    expect(await screen.findByText(/does not accept gain changes while it is streaming/)).toBeInTheDocument();
    expect(await screen.findByRole('slider', { name: 'Overall gain' })).toBeDisabled();
  });

  it('says so when the receiver has no gain control and no AGC', async () => {
    const h = withCapabilities((caps) => {
      caps.gain = { stages: [], overall: null, presets: [] };
      caps.agcModes = [];
    });
    renderPage(h);
    await openDialog('Receiver');
    expect(await screen.findByText('This receiver has no gain control.')).toBeInTheDocument();
  });

  it('suggests lowering the gain next to the controls when the spectrum is close to full scale', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'performance'] });
    const h = harness({ status: gainStatus() });
    renderPage(h);
    await vi.waitFor(() => {
      expect(h.spectrum).toHaveLength(1);
    });
    expect(screen.queryByText('Lower the gain')).not.toBeInTheDocument();
    sendFrame(h, { bins: toneBins(64, 20, -1), seq: 1 });
    act(() => {
      vi.advanceTimersByTime(600);
    });
    await openDialog('Receiver');
    expect(screen.getByText('Lower the gain')).toBeInTheDocument();
  });

  it('is available in Brazilian Portuguese', async () => {
    renderPage(harness({ status: gainStatus() }), 'pt-BR');
    await openDialog('Receptor');
    expect(await screen.findByText('Ganho')).toBeInTheDocument();
    expect(await screen.findByRole('slider', { name: 'Ganho geral' })).toBeInTheDocument();
  });
});

describe('Spectrum permissions', () => {
  it('shows a closed receiver without the Connect button to a user without sdr.control', async () => {
    const closed = device({
      availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
    });
    const h = harness({ list: listOf(closed) });
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['spectrum.view'])}>
          <SpectrumPage services={h.services} />
        </PermissionsProvider>
      </TestProviders>,
    );
    expect(await screen.findByText('The receiver is not connected')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Connect' })).toBeNull();
  });
});
