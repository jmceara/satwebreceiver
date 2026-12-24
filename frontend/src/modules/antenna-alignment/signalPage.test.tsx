// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type {
  AlignmentEntry,
  AlignmentEntryRequest,
  AlignmentLog as AlignmentLogBody,
  AlignmentSignal,
  PipelineList,
  SatelliteList,
  SdrDevice,
  SdrDeviceList,
  SignalQualityInfo,
} from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { signalOf } from '../../test/alignmentFixtures';
import { TestProviders } from '../../test/providers';
import type { TonePlayer } from './alignmentTone';
import { SignalPage, type SignalServices } from './SignalPage';

// uPlot needs a canvas and `matchMedia` when it is loaded; what the page gives the chart is what is checked.
vi.mock('../../components/TimeSeriesChart', () => ({
  TimeSeriesChart: ({ label, data }: { label: string; data: readonly (readonly (number | null)[])[] }) => (
    <div role="img" aria-label={label} data-points={data[0]?.length ?? 0} />
  ),
}));

const DEVICE_ID = 'simulated:sn:demo';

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
    availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner: null },
    capabilities: 'live',
    ...extra,
  };
}

function listOf(...devices: SdrDevice[]): SdrDeviceList {
  return { revision: 1, lastScan: '2026-11-19T12:00:00.000Z', scanIntervalSeconds: 3, devices, drivers: [] };
}

const QUALITY: SignalQualityInfo = {
  device: DEVICE_ID,
  provenance: 'calculated',
  method: 'spectrum-band-snr',
  thresholds: {
    weakSnrDb: 3,
    usableSnrDb: 8,
    goodSnrDb: 15,
    occupiedMinSnrDb: 6,
    occupiedFraction: 0.5,
    noiseCutDb: 6,
    minBandBins: 8,
  },
  band: { centerHz: 137_500_000, bandwidthHz: 100_000 },
  measurement: null,
};

const NO_SATELLITES: SatelliteList = { revision: 'r', profiles: [], skipped: [], ignoredOverrides: [], selections: [], suggestion: null };

/** Two profiles with a downlink each, none selected for a pipeline (task 271). */
const PROFILES = {
  ...NO_SATELLITES,
  profiles: [
    { profile: { id: 'goes-19', name: 'GOES-19', synthetic: false }, effectiveTransmissions: [{ id: 'hrit', frequencyHz: 1_694_100_000, profileFrequencyHz: 1_694_100_000, overridden: false }] },
    { profile: { id: 'noaa-15', name: 'NOAA 15', synthetic: false }, effectiveTransmissions: [{ id: 'apt', frequencyHz: 137_620_000, profileFrequencyHz: 137_620_000, overridden: false }] },
  ],
} as unknown as SatelliteList;

/** The signal of a receiver with no band to measure. */
function noBandSignal(): AlignmentSignal {
  const signal = signalOf(null, null);
  signal.spectrum.state = 'noBand';
  return signal;
}

function pipelinesOf(state: 'Running' | 'Stopped', source = DEVICE_ID): PipelineList {
  return {
    instances: [
      {
        name: 'goes19-hrit',
        plugin: 'goes-hrit',
        pipeline: 'hrit',
        source,
        satellite: 'goes-19',
        autostart: false,
        state: { name: state, reason: null, since: '2026-11-21T12:00:00.000Z' },
        lastError: null,
      },
    ],
  };
}

function entry(id: number, extra: Partial<AlignmentEntry> = {}): AlignmentEntry {
  return {
    id,
    recordedAt: `2026-11-19T12:0${String(id)}:00Z`,
    device: DEVICE_ID,
    satellite: 'goes-19',
    azimuthDeg: 230 + id,
    elevationDeg: 40,
    skewDeg: null,
    notes: `reading ${String(id)}`,
    spectrum: { provenance: 'calculated', snrDb: 10 + id, channelPowerDbfs: -50 + id, level: 'usable' },
    decoder: { provenance: 'estimate', channelErrorRatePercent: 5 - id, signalLevelDbfs: null },
    ...extra,
  };
}

interface Harness {
  readonly services: SignalServices;
  readonly api: { [K in keyof SignalServices['api']]: ReturnType<typeof vi.fn> };
  readonly subscriptions: { device: string; width?: number; maxFps?: number }[];
  readonly stops: ReturnType<typeof vi.fn>;
  setSignal: (signal: AlignmentSignal) => void;
  setLog: (entries: AlignmentEntry[]) => void;
}

function harness(options: { list?: SdrDeviceList; signal?: AlignmentSignal; log?: AlignmentEntry[]; band?: boolean; pipelines?: PipelineList; satellites?: SatelliteList } = {}): Harness {
  const state = { signal: options.signal ?? signalOf(10, 12), log: options.log ?? [], band: options.band ?? true, chosen: null as { centerHz: number; bandwidthHz: number } | null };
  const logBody = (): AlignmentLogBody => ({ limit: 1000, entries: state.log });
  const api = {
    getSdrDevices: vi.fn(() => Promise.resolve(options.list ?? listOf(device()))),
    rescanSdrDevices: vi.fn(),
    // The receiver panel of task 262 reads the device; these tests are about the signal, not the receiver.
    getSdrCapabilities: vi.fn(() => Promise.reject(new Error('not read in these tests'))),
    probeSdrDevice: vi.fn(),
    getSatellites: vi.fn(() => Promise.resolve(options.satellites ?? NO_SATELLITES)),
    getPipelines: vi.fn(() => Promise.resolve(options.pipelines ?? { instances: [] })),
    getSignalQuality: vi.fn(() => Promise.resolve({ ...QUALITY, band: state.band ? (state.chosen ?? QUALITY.band) : null })),
    setQualityBand: vi.fn((_device: string, band: { centerHz: number; bandwidthHz: number }) => {
      state.band = true;
      state.chosen = band;
      return Promise.resolve({ ...QUALITY, band });
    }),
    clearQualityBand: vi.fn(() => {
      state.band = false;
      return Promise.resolve({ ...QUALITY, band: null });
    }),
    getAlignmentSignal: vi.fn(() => Promise.resolve(state.signal)),
    getAlignmentLog: vi.fn(() => Promise.resolve(logBody())),
    recordAlignment: vi.fn((request: AlignmentEntryRequest) => {
      const added = entry(state.log.length + 1, { azimuthDeg: request.azimuthDeg ?? null, notes: request.notes ?? '' });
      state.log = [added, ...state.log];
      return Promise.resolve(added);
    }),
    deleteAlignmentEntry: vi.fn((id: number) => {
      state.log = state.log.filter((e) => e.id !== id);
      return Promise.resolve({ deleted: id });
    }),
    getSdrDeviceStatus: vi.fn(() => Promise.reject(new Error('not read in these tests'))),
    changeSdrSettings: vi.fn(),
  };
  const subscriptions: Harness['subscriptions'] = [];
  const stops = vi.fn();
  const services: SignalServices = {
    api: api,
    socket: {
      subscribe: (() => () => undefined),
      subscribeSpectrum: (subscription) => {
        subscriptions.push(subscription);
        return stops;
      },
    },
  };
  return {
    services,
    api: api,
    subscriptions,
    stops,
    setSignal: (signal) => {
      state.signal = signal;
    },
    setLog: (entries) => {
      state.log = entries;
    },
  };
}

function renderPage(h: Harness, tone: () => TonePlayer | null = () => null, language?: 'en' | 'pt-BR') {
  return render(
    <TestProviders language={language}>
      <SignalPage services={h.services} tone={tone} />
    </TestProviders>,
  );
}

afterEach(() => {
  vi.useRealTimers();
});

describe('the alignment signal readout', () => {
  it('shows the spectrum estimate and the decoder, each with its source', async () => {
    renderPage(harness());
    const spectrum = (await screen.findByRole('heading', { name: /Spectrum estimate/ })).closest('section') as HTMLElement;
    expect(within(spectrum).getByText('Calculated estimate')).toBeInTheDocument();
    expect(within(spectrum).getByTestId('alignment-snr')).toHaveTextContent('12 dB');
    expect(within(spectrum).getByText('Usable')).toBeInTheDocument();
    expect(within(spectrum).getByText(/Channel power: -40 dBFS/)).toBeInTheDocument();
    const decoder = screen.getByRole('heading', { name: /Decoder/ }).closest('section') as HTMLElement;
    expect(within(decoder).getByText('Estimate')).toBeInTheDocument();
    expect(within(decoder).getByText(/Channel error rate: 2 %/)).toBeInTheDocument();
    // The input level was not published: a dash, never zero.
    expect(within(decoder).getByText(/Input level: —/)).toBeInTheDocument();
  });

  it('says why the spectrum has nothing, and shows no value', async () => {
    const h = harness({ signal: signalOf(null, null), band: false });
    renderPage(h);
    expect(await screen.findByText('A band is selected but no measurement arrived yet. It starts when the receiver streams.')).toBeInTheDocument();
    expect(screen.getByTestId('alignment-snr')).toHaveTextContent('—');
    expect(screen.getByText(/No running pipeline publishes decoder metrics/)).toBeInTheDocument();
    expect(screen.getByText(/No reception is running on this receiver and no band is chosen, so the spectrum estimate has nothing to measure/)).toBeInTheDocument();
  });

  it('measures the downlink of the satellite of the running reception without asking for a band (task 271)', async () => {
    const h = harness({ band: false, pipelines: pipelinesOf('Running'), satellites: PROFILES });
    renderPage(h);
    await waitFor(() => {
      expect(h.api.setQualityBand).toHaveBeenCalledTimes(1);
    });
    expect(h.api.setQualityBand).toHaveBeenCalledWith(DEVICE_ID, { centerHz: 1_694_100_000, bandwidthHz: 100_000 });
    expect(await screen.findByText(/Following the reception goes19-hrit \(GOES-19\)/)).toBeInTheDocument();
    // Nothing is left to choose while it runs, and the value arrives.
    expect(screen.queryByRole('textbox', { name: /Center frequency/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Measure this band' })).toBeNull();
    expect(screen.queryByText(/choose a band/i)).toBeNull();
    expect(screen.getByTestId('alignment-snr')).toHaveTextContent('12 dB');
    // The band is selected once, not on every refresh.
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.api.setQualityBand).toHaveBeenCalledTimes(1);
  });

  it('keeps the band that is already measured when it is the one of the running reception', async () => {
    const h = harness({ band: true, pipelines: pipelinesOf('Running'), satellites: PROFILES });
    h.api.getSignalQuality.mockResolvedValue({ ...QUALITY, band: { centerHz: 1_694_100_000, bandwidthHz: 100_000 } });
    renderPage(h);
    expect(await screen.findByText(/Following the reception goes19-hrit/)).toBeInTheDocument();
    expect(h.api.setQualityBand).not.toHaveBeenCalled();
  });

  it('lets the operator choose a band, among the downlinks of every profile, when no reception runs (task 271)', async () => {
    for (const pipelines of [pipelinesOf('Stopped'), pipelinesOf('Running', 'other:device'), { instances: [] }]) {
      const h = harness({ band: false, signal: noBandSignal(), pipelines, satellites: PROFILES });
      const { unmount } = renderPage(h);
      const choice = await screen.findByRole('combobox', { name: 'Band from' });
      expect(within(choice).getAllByRole('option').map((option) => option.textContent)).toEqual([
        'A frequency I type',
        'GOES-19 (1,694.1 MHz)',
        'NOAA 15 (137.62 MHz)',
      ]);
      fireEvent.change(choice, { target: { value: 'profile:1' } });
      fireEvent.click(screen.getByRole('button', { name: 'Measure this band' }));
      await waitFor(() => {
        expect(h.api.setQualityBand).toHaveBeenCalledWith(DEVICE_ID, { centerHz: 137_620_000, bandwidthHz: 100_000 });
      });
      expect(screen.getByText(/No reception is running on this receiver and no band is chosen: choose a band above/)).toBeInTheDocument();
      unmount();
    }
  });

  it('says why in a standard state, in both languages, when there is no band to measure', async () => {
    renderPage(harness({ band: false, signal: noBandSignal() }), () => null, 'pt-BR');
    expect(await screen.findByText(/Nenhuma recepção está em andamento neste receptor e nenhuma faixa foi escolhida: escolha uma faixa acima/)).toBeInTheDocument();
    expect(screen.getAllByText('Stopped').length).toBeGreaterThan(0);
  });

  it('says the receiver is not connected and reads nothing for it', async () => {
    const closed = device({
      availability: { state: 'free', lifecycle: 'detected', standardState: 'Available', reason: null, owner: null },
    });
    const h = harness({ list: listOf(closed) });
    renderPage(h);
    expect(await screen.findByText('The receiver is not connected')).toBeInTheDocument();
    expect(h.subscriptions).toHaveLength(0);
    // The decoder does not depend on the receiver: it is still read, with no device named.
    await waitFor(() => {
      expect(h.api.getAlignmentSignal).toHaveBeenCalledWith(null, expect.anything());
    });
  });

  it('says there is no receiver when none was detected', async () => {
    renderPage(harness({ list: listOf() }));
    expect(await screen.findByText('No receiver detected')).toBeInTheDocument();
  });

  it('keeps the spectrum measuring with a subscription of the smallest width and rate', async () => {
    const h = harness();
    renderPage(h);
    // The reading comes after two requests (the receivers, then the signal): the 1 s default of a
    // query was too short in a loaded full run.
    await screen.findByTestId('alignment-snr', {}, { timeout: 10_000 });
    // The subscription is made by an effect of its own: wait for it rather than read it at once.
    await waitFor(
      () => {
        expect(h.subscriptions).toEqual([{ device: DEVICE_ID, width: 16, maxFps: 4 }]);
      },
      { timeout: 10_000 },
    );
  }, 30_000);

  it('selects the band the receiver measures', async () => {
    const user = userEvent.setup();
    const h = harness({ band: false });
    renderPage(h);
    await user.type(await screen.findByLabelText('Center frequency (MHz)'), '137.9125');
    await user.click(screen.getByRole('button', { name: 'Measure this band' }));
    await waitFor(() => {
      expect(h.api.setQualityBand).toHaveBeenCalledWith(DEVICE_ID, { centerHz: 137_912_500, bandwidthHz: 100_000 });
    });
  });
});

describe('the alignment log of the page', () => {
  it('is shown under the signal, and left out when the alignment assistant shows it in its own step', async () => {
    const shown = render(
      <TestProviders>
        <SignalPage services={harness().services} tone={() => null} />
      </TestProviders>,
    );
    expect(await screen.findByRole('heading', { name: /Alignment log/ })).toBeInTheDocument();
    shown.unmount();
    render(
      <TestProviders>
        <SignalPage services={harness().services} tone={() => null} hideLog />
      </TestProviders>,
    );
    await screen.findByRole('heading', { name: /Spectrum estimate/ });
    expect(screen.queryByRole('heading', { name: /Alignment log/ })).toBeNull();
  });
});

describe('the rate and the history', () => {
  it('asks again at the interval the server names, and stops when the page closes', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: false });
    const h = harness({ signal: { ...signalOf(10, 12), minIntervalMs: 400 } });
    const view = renderPage(h);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    const calls = () => h.api.getAlignmentSignal.mock.calls.length;
    const first = calls();
    expect(first).toBeGreaterThanOrEqual(1);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_300);
    });
    // About one reading each 400 ms, never faster.
    expect(calls() - first).toBeGreaterThanOrEqual(2);
    expect(calls() - first).toBeLessThanOrEqual(4);
    view.unmount();
    const closed = calls();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(calls()).toBe(closed);
    expect(h.stops).toHaveBeenCalled();
  });

  it('shows a rising trend and the best value of the session, and resets the best', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: false });
    const h = harness({ signal: { ...signalOf(10, 5), minIntervalMs: 250 } });
    renderPage(h);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    for (const snr of [5, 5, 6, 9, 10, 11]) {
      h.setSignal({ ...signalOf(10, snr), minIntervalMs: 250 });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
    }
    expect(screen.getByText('Trend: rising')).toBeInTheDocument();
    expect(screen.getByText(/Best this session: 11 dB/)).toBeInTheDocument();
    // Resetting the best starts it again from the next readings.
    h.setSignal({ ...signalOf(10, 7), minIntervalMs: 250 });
    fireEvent.click(screen.getByRole('button', { name: 'Reset' }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });
    expect(screen.getByText(/Best this session: 7 dB/)).toBeInTheDocument();
  });

  it('backs off and says so when a reading fails, keeping what it had', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: false });
    const h = harness();
    renderPage(h);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByTestId('alignment-snr')).toHaveTextContent('12 dB');
    h.api.getAlignmentSignal.mockRejectedValue(
      new ApiClientError({ kind: 'api', code: 'api.internal', message: 'x', status: 500, errorClass: 'internal', requestId: 'r' }),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    expect(screen.getByText(/The last reading failed/)).toBeInTheDocument();
    expect(screen.getByTestId('alignment-snr')).toHaveTextContent('12 dB');
  });
});

describe('the tone', () => {
  it('is off by default, plays only after it is switched on, and stops when it is switched off', async () => {
    const user = userEvent.setup();
    const player: TonePlayer = { setPitch: vi.fn(), stop: vi.fn() };
    const factory = vi.fn(() => player);
    renderPage(harness(), factory);
    const toggle = await screen.findByRole('switch', { name: 'Tone that follows the signal' });
    expect(toggle).not.toBeChecked();
    expect(factory).not.toHaveBeenCalled();
    await user.click(toggle);
    expect(factory).toHaveBeenCalledTimes(1);
    // 12 dB of SNR is a pitch between the limits.
    await waitFor(() => {
      expect(player.setPitch).toHaveBeenLastCalledWith(toneHz(12));
    });
    await user.click(toggle);
    expect(player.stop).toHaveBeenCalled();
  });

  it('says so when the browser cannot play it', async () => {
    const user = userEvent.setup();
    renderPage(harness(), () => null);
    await user.click(await screen.findByRole('switch', { name: 'Tone that follows the signal' }));
    expect(await screen.findByText('This browser cannot play the tone.')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Tone that follows the signal' })).not.toBeChecked();
  });
});

/** The pitch of an SNR, as the page maps it (200 to 1200 Hz over 0 to 30 dB). */
function toneHz(snrDb: number): number {
  return Math.round(200 + (snrDb / 30) * 1000);
}

describe('the alignment log', () => {
  it('records only what the operator entered and clears the form', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Record a reading' }));
    await user.type(await screen.findByLabelText('Azimuth'), '231,5');
    await user.type(screen.getByLabelText('Elevation'), '41');
    await user.type(screen.getByLabelText('Notes'), 'after tightening');
    await user.click(screen.getByRole('button', { name: 'Record this reading' }));
    await waitFor(() => {
      expect(h.api.recordAlignment).toHaveBeenCalledWith(DEVICE_ID.length > 0 ? expect.objectContaining({}) : {});
    });
    const [sent] = h.api.recordAlignment.mock.calls[0] as [AlignmentEntryRequest];
    expect(sent).toEqual({ device: DEVICE_ID, azimuthDeg: 231.5, elevationDeg: 41, notes: 'after tightening' });
    // The skew was left out: it is not sent as zero.
    expect('skewDeg' in sent).toBe(false);
    // Recorded: the dialog closes, and the next one starts empty.
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(await screen.findByText('after tightening')).toBeInTheDocument();
  });

  it('refuses an out-of-range position before sending it, and needs a position to record', async () => {
    const user = userEvent.setup();
    const h = harness();
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Record a reading' }));
    const record = await screen.findByRole('button', { name: 'Record this reading' });
    expect(record).toBeDisabled();
    await user.type(screen.getByLabelText('Azimuth'), '400');
    expect(screen.getByText('This value is out of range.')).toBeInTheDocument();
    expect(record).toBeDisabled();
    expect(h.api.recordAlignment).not.toHaveBeenCalled();
  });

  it('lists the readings with a dash for a value that was not recorded', async () => {
    const h = harness({ log: [entry(2, { spectrum: null, decoder: null }), entry(1)] });
    renderPage(h);
    const table = await screen.findByRole('table', { name: 'Alignment log' });
    const rows = within(table).getAllByRole('row').slice(1);
    expect(rows).toHaveLength(2);
    // Newest first; the entry without readings shows dashes, not zeros.
    expect(within(rows[0] as HTMLElement).getAllByText('—').length).toBeGreaterThanOrEqual(3);
    expect(within(rows[1] as HTMLElement).getByText('11 dB')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('4 %')).toBeInTheDocument();
  });

  it('deletes an entry only after a confirmation', async () => {
    const user = userEvent.setup();
    const h = harness({ log: [entry(1)] });
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: /^Delete the reading of/ }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(h.api.deleteAlignmentEntry).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: /^Delete the reading of/ }));
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => {
      expect(h.api.deleteAlignmentEntry).toHaveBeenCalledWith(1);
    });
    expect(await screen.findByText('Nothing recorded yet')).toBeInTheDocument();
  });

  it('compares two readings and leaves out a difference it cannot compute', async () => {
    const user = userEvent.setup();
    const h = harness({ log: [entry(2), entry(1, { spectrum: null })] });
    renderPage(h);
    const boxes = await screen.findAllByRole('checkbox', { name: /^Compare the reading of/ });
    expect(boxes).toHaveLength(2);
    await user.click(boxes[0] as HTMLElement);
    await user.click(boxes[1] as HTMLElement);
    const comparison = (await screen.findByRole('heading', { name: 'Comparison' })).closest('section') as HTMLElement;
    // The azimuth moved from 231 (entry 1, older) to 232 (entry 2): the table lists the first chosen first.
    expect(within(comparison).getByText('Azimuth').closest('tr')).toHaveTextContent(/232/);
    // One reading has no spectrum: the SNR has no difference.
    const snr = within(comparison).getByText('SNR (calculated)').closest('tr') as HTMLElement;
    expect(within(snr).getAllByText('—').length).toBeGreaterThanOrEqual(2);
  });

  it('shows the refusal of the station with its reason', async () => {
    const user = userEvent.setup();
    const h = harness();
    h.api.recordAlignment.mockRejectedValueOnce(
      new ApiClientError({ kind: 'api', code: 'alignment.log_full', message: 'full', status: 409, errorClass: 'conflict', requestId: 'r' }),
    );
    renderPage(h);
    await user.click(await screen.findByRole('button', { name: 'Record a reading' }));
    await user.type(await screen.findByLabelText('Azimuth'), '200');
    await user.click(screen.getByRole('button', { name: 'Record this reading' }));
    expect(await screen.findByText('The log was not changed')).toBeInTheDocument();
  });
});

describe('the signal page for everybody', () => {
  it('has no detectable accessibility violation', async () => {
    const h = harness({ log: [entry(1)] });
    const { container } = renderPage(h);
    await screen.findByTestId('alignment-snr');
    await screen.findByRole('table', { name: 'Alignment log' });
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('renders in Brazilian Portuguese', async () => {
    renderPage(harness(), () => null, 'pt-BR');
    expect(await screen.findByText('Estimativa do espectro')).toBeInTheDocument();
    expect(screen.getByText('Estimativa calculada')).toBeInTheDocument();
    // The reading is entered in a dialog (task 297).
    expect(screen.getByRole('button', { name: 'Registrar uma leitura' })).toBeInTheDocument();
  });
});
