// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type {
  AlignmentEntry,
  AlignmentEntryRequest,
  AlignmentSignal,
  PipelineList,
  SatelliteList,
  SdrAppliedGain,
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrDevice,
  SdrDeviceStatus,
  SdrGainModel,
  SdrLiveSetting,
  SdrSettingsRequest,
  SignalQualityInfo,
} from '../../api/types';
import { signalOf } from '../../test/alignmentFixtures';
import { TestProviders } from '../../test/providers';
import { accessibilityViolations } from '../../test/axe';
import { expectAccessibleInBothThemes } from '../../test/themes';
import type { FieldDevice } from './FieldSignal';
import { SignalPage, type SignalServices } from './SignalPage';
import { PUSH_SETTLE_MS, REPEAT_DELAY_MS, REPEAT_INTERVAL_MS } from './useLiveGain';

vi.mock('../../components/TimeSeriesChart', () => ({
  TimeSeriesChart: ({ label }: { label: string }) => <div role="img" aria-label={label} />,
}));

const ID = 'simulated:sn:field';
const STEPPED: SdrGainModel = { stages: [], overall: { kind: 'ranges', ranges: [{ min: 0, max: 45, step: 0.5 }] }, presets: [] };
const LIST: SdrGainModel = { stages: [], overall: { kind: 'list', values: [0, 10, 20, 30, 40] }, presets: [] };

function device(owner: { pipeline: string; liveSettings?: SdrLiveSetting[] } | null = null, lifecycle: SdrDevice['availability']['lifecycle'] = 'streaming'): SdrDevice {
  return {
    id: ID,
    driver: 'simulated',
    manufacturer: 'SatWebReceiver',
    model: 'Simulated receiver',
    serial: null,
    firmware: null,
    simulated: true,
    stableIdentifier: true,
    detected: true,
    configured: true,
    availability: { state: 'owned', lifecycle, standardState: 'Running', reason: null, owner },
    capabilities: 'live',
  };
}

function capabilities(gain: SdrGainModel, gainWhileStreaming = true, biasTee = false, agcModes: string[] = ['auto']): SdrCapabilities {
  return {
    revision: 1,
    frequencies: { kind: 'ranges', ranges: [{ min: 1, max: 2, step: null }] },
    sampleRates: { kind: 'list', values: [1] },
    bandwidths: null,
    gain,
    agcModes,
    biasTee: biasTee
      ? { supported: true, readback: true, voltageMv: 4500, maxCurrentMa: 50, limitations: ['Shared with the LNA port.'] }
      : { supported: false, readback: null, voltageMv: null, maxCurrentMa: null, limitations: [] },
    temperatureSensor: false,
    formats: [{ format: 'cu8', resolutionBits: 8 }],
    streamingChanges: { frequency: true, sampleRate: false, bandwidth: false, gain: gainWhileStreaming, agc: true, biasTee: true },
    deviceSettings: [],
  };
}

const QUALITY: SignalQualityInfo = {
  device: ID,
  provenance: 'calculated',
  method: 'spectrum-band-snr',
  thresholds: { weakSnrDb: 3, usableSnrDb: 8, goodSnrDb: 15, occupiedMinSnrDb: 6, occupiedFraction: 0.5, noiseCutDb: 6, minBandBins: 8 },
  band: { centerHz: 1_694_100_000, bandwidthHz: 1_000_000 },
  measurement: null,
};
const NO_SATELLITES: SatelliteList = { revision: 'r', profiles: [], skipped: [], ignoredOverrides: [], selections: [], suggestion: null };

interface Options {
  readonly gain?: SdrGainModel;
  readonly gainWhileStreaming?: boolean;
  readonly applied?: SdrAppliedGain;
  readonly agc?: string | null;
  readonly owner?: { pipeline: string; liveSettings?: SdrLiveSetting[] } | null;
  readonly lifecycle?: SdrDevice['availability']['lifecycle'];
  /** The receiver has a Bias-T (task 262). */
  readonly biasTee?: boolean;
  /** The AGC modes it declares; `['auto']` by default. */
  readonly agcModes?: string[];
  /** The signal of each poll. */
  readonly signal?: () => AlignmentSignal;
  /** What the device applies for a request (its resolution); the request itself by default. */
  readonly resolve?: (requested: number) => number;
}

function harness(options: Options = {}) {
  const state: { gain: SdrAppliedGain; agc: string | null; bias: boolean } = { gain: options.applied ?? { overallDb: 30 }, agc: options.agc ?? null, bias: false };
  const statusOf = (): SdrDeviceStatus => ({
    device: ID,
    state: { lifecycle: 'streaming', standardState: 'Running', reason: null },
    settings: { frequencyHz: 1_694_100_000, sampleRateSps: 2_400_000, bandwidthHz: null, gain: state.gain, agc: { mode: state.agc } },
    biasTee:
      options.biasTee === true
        ? { support: 'supported', enabled: state.bias, provenance: 'read_back', storedChoice: state.bias }
        : { support: 'unsupported', enabled: null, provenance: null, storedChoice: null },
  });
  const answer: SdrCapabilitiesAnswer = {
    device: ID,
    source: 'live',
    observedAt: null,
    capabilities: capabilities(options.gain ?? STEPPED, options.gainWhileStreaming ?? true, options.biasTee ?? false, options.agcModes ?? ['auto']),
  };
  const api = {
    getSdrDevices: vi.fn(() => Promise.resolve({ revision: 1, lastScan: null, scanIntervalSeconds: 3, devices: [device(options.owner ?? null, options.lifecycle ?? 'streaming')], drivers: [] })),
    rescanSdrDevices: vi.fn(),
    getSdrCapabilities: vi.fn(() => Promise.resolve(answer)),
    probeSdrDevice: vi.fn(),
    getSatellites: vi.fn((): Promise<SatelliteList> => Promise.resolve(NO_SATELLITES)),
    getPipelines: vi.fn((): Promise<PipelineList> => Promise.resolve({ instances: [] })),
    getSignalQuality: vi.fn(() => Promise.resolve(QUALITY)),
    setQualityBand: vi.fn(),
    clearQualityBand: vi.fn(),
    getAlignmentSignal: vi.fn(() => Promise.resolve(options.signal?.() ?? signalOf(null, 12))),
    getAlignmentLog: vi.fn(() => Promise.resolve({ limit: 1000, entries: [] })),
    recordAlignment: vi.fn(
      (request: AlignmentEntryRequest): Promise<AlignmentEntry> =>
        Promise.resolve({
          id: 7,
          recordedAt: '2026-11-19T12:00:00Z',
          device: request.device ?? null,
          satellite: null,
          azimuthDeg: null,
          elevationDeg: null,
          skewDeg: null,
          notes: '',
          spectrum: null,
          decoder: null,
          gain: state.gain,
        }),
    ),
    deleteAlignmentEntry: vi.fn(),
    getSdrDeviceStatus: vi.fn(() => Promise.resolve(statusOf())),
    changeSdrSettings: vi.fn((_id: string, changes: SdrSettingsRequest): Promise<SdrDeviceStatus> => {
      const gain = changes.gain;
      if (changes.agc !== undefined) state.agc = changes.agc.mode;
      if (changes.biasTee !== undefined) state.bias = changes.biasTee;
      if (gain !== undefined && 'overallDb' in gain) state.gain = { overallDb: (options.resolve ?? ((v) => v))(gain.overallDb) };
      else if (gain !== undefined && 'preset' in gain) state.gain = gain;
      return Promise.resolve(statusOf());
    }),
  };
  const listeners: ((data: unknown) => void)[] = [];
  const services: SignalServices = {
    api,
    socket: {
      subscribe: (channel, accept, subscriber) => {
        if (channel !== 'sdr.status') return () => undefined;
        const listener = (data: unknown) => {
          if (accept(data)) subscriber.onEvent({ channel, seq: 1, time: '2026-11-19T12:00:00.000Z', dropped: 0, data });
        };
        listeners.push(listener);
        return () => {
          listeners.splice(listeners.indexOf(listener), 1);
        };
      },
      subscribeSpectrum: () => () => undefined,
    },
  };
  /** Publishes a status on the `sdr.status` channel with this gain. */
  const push = (gain: SdrAppliedGain) => {
    const data = { event: 'statusChanged', devices: [{ ...statusOf(), settings: { ...statusOf().settings, gain } }] };
    for (const listener of [...listeners]) listener(data);
  };
  return { api, services, state, push };
}

const NO_BROWSER: FieldDevice = { wakeLock: null, vibrate: null };

function page(h: ReturnType<typeof harness>, language?: 'en' | 'pt-BR', browser: FieldDevice = NO_BROWSER) {
  return (
    <TestProviders language={language}>
      <SignalPage services={h.services} tone={() => null} initialField fieldDevice={browser} />
    </TestProviders>
  );
}

async function ready() {
  await waitFor(() => {
    expect(screen.getByTestId('gain-value')).toBeInTheDocument();
  });
  await waitFor(() => {
    expect(screen.getByTestId('gain-message')).not.toHaveTextContent(/Reading the receiver/);
  });
}

/** The tone, the vibration, the receiver switches and the thresholds are in the bottom sheet of the full-screen view (task 335). */
async function openOptions() {
  await userEvent.click(await screen.findByTestId('field-options'));
  return screen.getByRole('dialog', { name: 'Options' });
}

function press(testId: string) {
  fireEvent.pointerDown(screen.getByTestId(testId));
  fireEvent.pointerUp(screen.getByTestId(testId));
}

afterEach(() => {
  vi.useRealTimers();
  window.localStorage.clear();
});

describe('the field quality readout', () => {
  it('scores the spectrum SNR, shows the word and says the source', async () => {
    render(page(harness()));
    await waitFor(() => {
      expect(screen.getByTestId('field-percent')).toHaveTextContent('80%');
    });
    expect(screen.getByTestId('field-word')).toHaveTextContent('GOOD');
    expect(screen.getByTestId('field-source')).toHaveTextContent(/spectrum estimate/);
    expect(screen.getByRole('meter', { name: 'Signal quality' })).toHaveAttribute('aria-valuenow', '80');
    expect(screen.getByTestId('field-snr')).toHaveTextContent('12.0');
    expect(screen.getByTestId('field-viterbi')).toHaveTextContent('—');
    expect(screen.getByText('No decoder is running')).toBeInTheDocument();
    expect(screen.getByText(/not a calibrated measurement/)).toBeInTheDocument();
    expect(screen.getByTestId('field-view-wake')).toHaveTextContent(/cannot keep the screen on/);
  });

  it('scores the decoder when it runs, as the Viterbi figure Goestools users know', async () => {
    // The frame counter grows with each reading: the decoder is synchronized.
    let frames = 10;
    render(page(harness({ signal: () => signalOf((frames += 5), 12) })));
    // A channel error rate of 2 % is 328 corrections per frame: below the goal of 500.
    await waitFor(() => {
      expect(screen.getByTestId('field-viterbi')).toHaveTextContent('328');
    });
    expect(screen.getByText('Below the goal: good lock')).toBeInTheDocument();
    expect(screen.getByTestId('field-source')).toHaveTextContent(/decoder/);
    expect(screen.getByTestId('field-percent')).toHaveTextContent('88%');
  });

  it('scores 0 % and shows no Viterbi figure while the receiver is not open, whatever the decoder last held', async () => {
    let frames = 10;
    render(page(harness({ lifecycle: 'disconnected', signal: () => signalOf((frames += 5), 12) })));
    await waitFor(() => {
      expect(screen.getByTestId('field-percent')).toHaveTextContent('0%');
    });
    expect(screen.getByTestId('field-viterbi')).not.toHaveTextContent('328');
    expect(screen.getByTestId('field-source')).toHaveTextContent('The receiver is not open: nothing is received.');
  });

  it('gives a steady score when the page reads faster than the monitor samples the decoder (task 264)', async () => {
    // Four readings per monitor sample, as on a PC or a Pi 4 (the page polls every 250 ms, the monitor samples
    // every second); the counter grows from sample to sample. The page used to read a repeated sample as a loss of
    // lock and capped the score at 34 %, so it jumped between 88 % and 34 % and the trend flipped.
    let poll = 0;
    const shown: string[] = [];
    render(
      page(
        harness({
          signal: () => {
            const text = screen.queryByTestId('field-percent')?.textContent;
            if (text !== undefined && /\d/.test(text)) shown.push(text);
            const sample = Math.floor(poll / 4);
            poll += 1;
            const signal = signalOf(10 + 100 * sample, 12);
            const framesSynchronized = { ...signal.decoder.framesSynchronized, sampledAt: `2026-11-19T12:00:${String(sample).padStart(2, '0')}.000Z` };
            return { ...signal, decoder: { ...signal.decoder, framesSynchronized } };
          },
        }),
      ),
    );
    await waitFor(
      () => {
        expect(poll).toBeGreaterThanOrEqual(12);
      },
      { timeout: 6_000 },
    );
    expect(new Set(shown)).toEqual(new Set(['88%']));
    expect(screen.getByTestId('field-trend')).toHaveTextContent('steady');
  }, 10_000);

  it('keeps the screen on and vibrates only when switched on and the word improves', async () => {
    const release = vi.fn(() => Promise.resolve());
    const vibrate = vi.fn();
    const browser: FieldDevice = { wakeLock: vi.fn(() => Promise.resolve({ release })), vibrate };
    const h = harness();
    const view = render(page(h, undefined, browser));
    await waitFor(() => {
      expect(screen.getByTestId('field-view-wake')).toHaveTextContent('The screen stays on');
    });
    await openOptions();
    expect(screen.getByRole('switch', { name: /Vibrate/ })).not.toBeChecked();
    expect(screen.getByRole('switch', { name: /Tone/ })).not.toBeChecked();
    view.unmount();
    expect(release).toHaveBeenCalled();
    expect(vibrate).not.toHaveBeenCalled();
  });

  it('is in Brazilian Portuguese', async () => {
    render(page(harness(), 'pt-BR'));
    await waitFor(() => {
      expect(screen.getByTestId('field-word')).toHaveTextContent('BOM');
    });
    expect(screen.getByText('Qualidade do sinal')).toBeInTheDocument();
    await ready();
    expect(screen.getByRole('button', { name: 'Aumentar ganho' })).toBeInTheDocument();
  });

  it('returns to the full page with the X and with the link of the sheet', async () => {
    const first = render(page(harness()));
    await screen.findByTestId('field-mode');
    await userEvent.click(screen.getByRole('button', { name: 'Leave full screen' }));
    expect(screen.queryByTestId('field-mode')).toBeNull();
    expect(screen.getByRole('button', { name: /Field mode/ })).toBeInTheDocument();
    first.unmount();
    render(page(harness()));
    await openOptions();
    await userEvent.click(screen.getByRole('button', { name: 'Full page' }));
    expect(screen.queryByTestId('field-mode')).toBeNull();
    expect(screen.getByRole('button', { name: /Field mode/ })).toBeInTheDocument();
  });

  it('has no accessibility violations in either theme', async () => {
    const h = harness();
    await expectAccessibleInBothThemes(page(h));
  });
});

describe('the live gain', () => {
  it('shows the limits of the receiver and moves by its step, displaying the value the device reports', async () => {
    // The device resolves 30.5 to 30.4 dB: the display follows the device, not the request.
    const h = harness({ resolve: (v) => Math.round((v - 0.1) * 10) / 10 });
    render(page(h));
    await ready();
    expect(screen.getByTestId('gain-value')).toHaveTextContent('30 dB');
    expect(screen.getByTestId('gain-min')).toHaveTextContent('min 0 dB');
    expect(screen.getByTestId('gain-max')).toHaveTextContent('max 45 dB');
    expect(screen.getByText('Overall gain')).toBeInTheDocument();
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-value')).toHaveTextContent('30.4 dB');
    });
    expect(h.api.changeSdrSettings).toHaveBeenCalledWith(ID, { gain: { overallDb: 30.5 } });
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/Applied live/);
  });

  it('is at its limit at the maximum and sends nothing', async () => {
    const h = harness({ applied: { overallDb: 45 } });
    render(page(h));
    await ready();
    expect(screen.getByTestId('gain-up')).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByTestId('gain-down')).toHaveAttribute('aria-disabled', 'false');
    expect(screen.getByTestId('gain-message')).toHaveTextContent('Upper limit of this receiver reached.');
    press('gain-up');
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
  });

  it('is at its limit at the minimum of a list of values', async () => {
    const h = harness({ gain: LIST, applied: { overallDb: 0 } });
    render(page(h));
    await ready();
    expect(screen.getByTestId('gain-down')).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByTestId('gain-message')).toHaveTextContent('Lower limit of this receiver reached.');
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-value')).toHaveTextContent('10 dB');
    });
    expect(h.api.changeSdrSettings).toHaveBeenCalledWith(ID, { gain: { overallDb: 10 } });
  });

  it('repeats while held, one command at a time and at a bounded rate, and stops when let go', async () => {
    const h = harness();
    render(page(h));
    await ready();
    vi.useFakeTimers({ shouldAdvanceTime: false });
    fireEvent.pointerDown(screen.getByTestId('gain-up'));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(REPEAT_DELAY_MS - 10);
    });
    expect(h.api.changeSdrSettings).toHaveBeenCalledTimes(1);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10 + 3 * REPEAT_INTERVAL_MS);
    });
    // The first, then one after the delay and one per interval.
    expect(h.api.changeSdrSettings).toHaveBeenCalledTimes(5);
    fireEvent.pointerUp(screen.getByTestId('gain-up'));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10 * REPEAT_INTERVAL_MS);
    });
    expect(h.api.changeSdrSettings).toHaveBeenCalledTimes(5);
    expect(h.state.gain).toEqual({ overallDb: 32.5 });
    vi.useRealTimers();
    await waitFor(() => {
      expect(screen.getByTestId('gain-value')).toHaveTextContent('32.5 dB');
    });
  });

  it('is locked with the reason when the driver does not accept a change while receiving', async () => {
    const h = harness({ gain: LIST, gainWhileStreaming: false, applied: { overallDb: 20 } });
    render(page(h));
    await ready();
    expect(screen.getByTestId('gain-value')).toHaveTextContent('20 dB');
    expect(screen.getByTestId('gain-up')).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByTestId('gain-down')).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/does not accept a gain change while receiving/);
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/SDR Manager/);
    press('gain-up');
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
  });

  it('is locked while the AGC is on and while a pipeline reads the device', async () => {
    const agc = harness({ agc: 'auto' });
    const view = render(page(agc));
    await ready();
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/automatic gain control is on/);
    view.unmount();
    const owned = harness({ owner: { pipeline: 'goes-19-hrit' } });
    render(page(owned));
    await ready();
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/pipeline goes-19-hrit/);
    press('gain-down');
    expect(owned.api.changeSdrSettings).not.toHaveBeenCalled();
  });

  it('shows a refusal with its reason and stays on the real value', async () => {
    const h = harness();
    h.api.changeSdrSettings.mockImplementationOnce(() =>
      Promise.reject(
        new ApiClientError({ kind: 'api', code: 'sdr.out_of_range', message: 'Gain 30.5 dB is not accepted: 0 to 45 dB.', status: 400, errorClass: 'invalid_input', requestId: 'r' }),
      ),
    );
    render(page(h));
    await ready();
    press('gain-up');
    expect(await screen.findByText('The gain was not changed')).toBeInTheDocument();
    expect(h.api.getSdrDeviceStatus.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(screen.getByTestId('gain-value')).toHaveTextContent('30 dB');
  });

  it('restores the configured gain when leaving the page, unless the operator keeps the tried one', async () => {
    const h = harness();
    const view = render(page(h));
    await ready();
    expect(screen.getByTestId('gain-persistence')).toHaveTextContent(/put back when you leave/);
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-persistence')).toHaveTextContent('Leaving this page puts back 30 dB');
    });
    view.unmount();
    expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(ID, { gain: { overallDb: 30 } });

    const kept = harness();
    const second = render(page(kept));
    await ready();
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-keep')).toBeEnabled();
    });
    await userEvent.click(screen.getByTestId('gain-keep'));
    expect(screen.getByTestId('gain-persistence')).toHaveTextContent('Kept: 30.5 dB');
    second.unmount();
    expect(kept.api.changeSdrSettings).toHaveBeenCalledTimes(1);
  });

  it('restores the previous gain with one action', async () => {
    const h = harness();
    render(page(h));
    await ready();
    expect(screen.getByTestId('gain-restore')).toBeDisabled();
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-restore')).toHaveTextContent('Restore previous (30 dB)');
    });
    await userEvent.click(screen.getByTestId('gain-restore'));
    await waitFor(() => {
      expect(screen.getByTestId('gain-value')).toHaveTextContent('30 dB');
    });
    expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(ID, { gain: { overallDb: 30 } });
  });

  it('records the position with the gain the server stored', async () => {
    const h = harness();
    render(page(h));
    await ready();
    await userEvent.click(screen.getByTestId('field-record'));
    expect(h.api.recordAlignment).toHaveBeenCalledWith({ device: ID });
    expect(await screen.findByTestId('field-recorded')).toHaveTextContent(/entry 7 .* gain 30 dB/);
  });

  it('ignores a status pushed before its own answer and takes a later one (a change made elsewhere)', async () => {
    const h = harness();
    render(page(h));
    await ready();
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-value')).toHaveTextContent('30.5 dB');
    });
    // The channel repeats a message published before the change: the page stays on the answer.
    act(() => {
      h.push({ overallDb: 30 });
    });
    expect(screen.getByTestId('gain-value')).toHaveTextContent('30.5 dB');
    // After the settle window a push is newer than the page's reading and is shown.
    const now = Date.now();
    const clock = vi.spyOn(Date, 'now').mockReturnValue(now + PUSH_SETTLE_MS + 1);
    act(() => {
      h.push({ overallDb: 25 });
    });
    expect(screen.getByTestId('gain-value')).toHaveTextContent('25 dB');
    clock.mockRestore();
  });

  it('waits for the restore of a page that just closed before reading the receiver again', async () => {
    const h = harness();
    const first = render(page(h));
    await ready();
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-value')).toHaveTextContent('30.5 dB');
    });
    // The restore is slow to answer.
    let answer: () => void = () => undefined;
    h.api.changeSdrSettings.mockImplementationOnce((_id: string, changes: SdrSettingsRequest) => {
      return new Promise<SdrDeviceStatus>((resolve) => {
        answer = () => {
          if (changes.gain !== undefined && 'overallDb' in changes.gain) h.state.gain = { overallDb: changes.gain.overallDb };
          resolve(h.api.getSdrDeviceStatus.getMockImplementation()?.() as unknown as SdrDeviceStatus);
        };
      });
    });
    first.unmount();
    const reads = h.api.getSdrDeviceStatus.mock.calls.length;
    render(page(h));
    await screen.findByTestId('gain-message');
    expect(h.api.getSdrDeviceStatus.mock.calls.length).toBe(reads);
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/Reading the receiver/);
    await act(async () => {
      answer();
      await Promise.resolve();
    });
    await ready();
    expect(screen.getByTestId('gain-value')).toHaveTextContent('30 dB');
    expect(screen.getByTestId('gain-persistence')).toHaveTextContent(/put back when you leave/);
  });
});

describe('while a pipeline receives (task 262)', () => {
  const ALL: SdrLiveSetting[] = ['gain', 'agc', 'biasTee'];

  it('changes the gain live when the station allows it and says it applies to the running reception', async () => {
    const h = harness({ owner: { pipeline: 'goes-19-hrit', liveSettings: ALL } });
    render(page(h));
    await ready();
    expect(screen.getByTestId('gain-message')).toHaveTextContent('Applies to the running reception of goes-19-hrit');
    press('gain-up');
    await waitFor(() => {
      expect(screen.getByTestId('gain-value')).toHaveTextContent('30.5 dB');
    });
    expect(h.api.changeSdrSettings).toHaveBeenCalledWith(ID, { gain: { overallDb: 30.5 } });
  });

  it('stays locked when the station leaves the gain out, and for a driver that refuses it while receiving', async () => {
    const without = harness({ owner: { pipeline: 'goes-19-hrit', liveSettings: ['agc'] } });
    const view = render(page(without));
    await ready();
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/pipeline goes-19-hrit/);
    press('gain-up');
    expect(without.api.changeSdrSettings).not.toHaveBeenCalled();
    view.unmount();
    const driver = harness({ owner: { pipeline: 'goes-19-hrit', liveSettings: [] }, gainWhileStreaming: false });
    render(page(driver));
    await ready();
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/does not accept a gain change while receiving/);
    press('gain-up');
    expect(driver.api.changeSdrSettings).not.toHaveBeenCalled();
  });

  it('locks a switch the station does not let change under the pipeline, with the reason', async () => {
    const h = harness({ owner: { pipeline: 'goes-19-hrit', liveSettings: ['gain'] }, biasTee: true });
    render(page(h));
    await ready();
    await openOptions();
    const agc = screen.getByRole('switch', { name: 'Automatic gain control (AGC)' });
    const bias = screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' });
    expect(agc).toBeDisabled();
    expect(bias).toBeDisabled();
    expect(screen.getByTestId('field-agc')).toHaveTextContent(/pipeline goes-19-hrit/);
    expect(screen.getByTestId('field-bias')).toHaveTextContent(/pipeline goes-19-hrit/);
  });
});

describe('the AGC and Bias-T switches (task 262)', () => {
  it('shows Unsupported for a receiver without the feature and sends nothing', async () => {
    const h = harness({ agcModes: [], biasTee: false });
    render(page(h));
    await ready();
    await openOptions();
    expect(screen.getByTestId('field-agc')).toHaveTextContent('Unsupported');
    expect(screen.getByTestId('field-agc')).toHaveTextContent('This receiver has no AGC.');
    expect(screen.getByTestId('field-bias')).toHaveTextContent('Unsupported');
    expect(screen.queryByRole('switch', { name: /Bias-T/ })).toBeNull();
  });

  it('switches the AGC with the first declared mode, locks the gain while it is on, and reads back the state', async () => {
    const h = harness();
    render(page(h));
    await ready();
    await openOptions();
    const agc = screen.getByRole('switch', { name: 'Automatic gain control (AGC)' });
    expect(agc).not.toBeChecked();
    await userEvent.click(agc);
    expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(ID, { agc: { mode: 'auto' } });
    await waitFor(() => {
      expect(screen.getByRole('switch', { name: 'Automatic gain control (AGC)' })).toBeChecked();
    });
    expect(screen.getByTestId('gain-message')).toHaveTextContent(/automatic gain control is on/);
    await userEvent.click(screen.getByRole('switch', { name: 'Automatic gain control (AGC)' }));
    expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(ID, { agc: { mode: null } });
  });

  it('asks before powering the antenna input, with the limits the driver declares, and sends nothing on cancel', async () => {
    const h = harness({ biasTee: true });
    render(page(h));
    await ready();
    await openOptions();
    await userEvent.click(screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' }));
    expect(screen.getByText('Power the antenna input?')).toBeInTheDocument();
    expect(screen.getByTestId('field-bias-limits')).toHaveTextContent('Output: 4.5 V.');
    expect(screen.getByTestId('field-bias-limits')).toHaveTextContent('At most 50 mA.');
    expect(screen.getByTestId('field-bias-limits')).toHaveTextContent('Shared with the LNA port.');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(h.api.changeSdrSettings).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' }));
    await userEvent.click(screen.getByRole('button', { name: 'Switch it on' }));
    expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(ID, { biasTee: true });
    await waitFor(() => {
      expect(screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' })).toBeChecked();
    });
    // Switching off needs no confirmation.
    await userEvent.click(screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' }));
    expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(ID, { biasTee: false });
  });

  it('puts the AGC back when leaving, never the Bias-T', async () => {
    const h = harness({ biasTee: true });
    const view = render(page(h));
    await ready();
    await openOptions();
    await userEvent.click(screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' }));
    await userEvent.click(screen.getByRole('button', { name: 'Switch it on' }));
    await waitFor(() => {
      expect(screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' })).toBeChecked();
    });
    await userEvent.click(screen.getByRole('switch', { name: 'Automatic gain control (AGC)' }));
    await waitFor(() => {
      expect(screen.getByTestId('gain-persistence')).toHaveTextContent('Leaving this page puts back');
    });
    view.unmount();
    // The AGC goes back off (the configured state); the gain is unchanged, and the Bias-T stays on.
    expect(h.api.changeSdrSettings).toHaveBeenLastCalledWith(ID, { agc: { mode: null } });
    expect(h.state.bias).toBe(true);
  });

  it('shows a refusal of a switch with its reason', async () => {
    const h = harness({ biasTee: true });
    h.api.changeSdrSettings.mockImplementationOnce(() =>
      Promise.reject(
        new ApiClientError({ kind: 'api', code: 'api.device_owned_by_pipeline', message: 'The SDR device is read by the pipeline `main`.', status: 409, errorClass: 'conflict', requestId: 'r' }),
      ),
    );
    render(page(h));
    await ready();
    await openOptions();
    await userEvent.click(screen.getByRole('switch', { name: 'Automatic gain control (AGC)' }));
    expect(await screen.findByText('The setting was not changed')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Automatic gain control (AGC)' })).not.toBeChecked();
  });

  it('is in Brazilian Portuguese', async () => {
    render(page(harness({ biasTee: true, owner: { pipeline: 'goes-19-hrit', liveSettings: ['gain', 'agc', 'biasTee'] } }), 'pt-BR'));
    await ready();
    await userEvent.click(screen.getByTestId('field-options'));
    expect(screen.getByRole('switch', { name: 'Controle automático de ganho (AGC)' })).toBeInTheDocument();
    expect(screen.getByTestId('field-bias')).toHaveTextContent('Vale para a recepção em andamento de goes-19-hrit');
  });

  it('has no accessibility violations in either theme with both switches', async () => {
    // The switches appear once the receiver was read, so each theme waits for them before the check.
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const view = render(page(harness({ biasTee: true, owner: { pipeline: 'goes-19-hrit', liveSettings: ['gain', 'agc', 'biasTee'] } })));
      await ready();
      await userEvent.click(screen.getByTestId('field-options'));
      expect(screen.getByTestId('field-switches')).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      view.unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the full Signal page (task 262)', () => {
  it('has the same receiver panel, with the gain and both switches', async () => {
    const h = harness({ biasTee: true });
    render(
      <TestProviders>
        <SignalPage services={h.services} tone={() => null} fieldDevice={NO_BROWSER} />
      </TestProviders>,
    );
    expect(await screen.findByText('Receiver gain, AGC and Bias-T')).toBeInTheDocument();
    await ready();
    expect(screen.getByRole('switch', { name: 'Automatic gain control (AGC)' })).toBeEnabled();
    expect(screen.getByRole('switch', { name: 'Bias-T (power to the antenna LNA)' })).toBeEnabled();
  });
});

describe('the full-screen Signal view (task 335)', () => {
  beforeEach(() => {
    window.history.replaceState(null, '', '/');
  });

  it('is the view of the shell: no page header, the Signal mode selected, the receiver named in the top bar', async () => {
    render(page(harness()));
    await screen.findByTestId('field-mode');
    expect(screen.getByTestId('field-view')).toBeInTheDocument();
    expect(screen.getByTestId('field-view-mode-signal')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('field-view-mode-point')).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByTestId('field-view-subtitle')).toHaveTextContent('Simulated receiver');
    expect(screen.getByRole('button', { name: 'Leave full screen' })).toBeInTheDocument();
  });

  it('is on screen from the first render, while the receivers are read, so a change of mode keeps the full screen', () => {
    const h = harness();
    h.api.getSdrDevices.mockImplementation(() => new Promise(() => undefined));
    render(page(h));
    expect(screen.getByTestId('field-view')).toBeInTheDocument();
    expect(screen.getByTestId('field-view-mode-signal')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Leave full screen' })).toBeInTheDocument();
  });

  it('keeps the view and offers a retry when the receivers cannot be read', async () => {
    const h = harness();
    h.api.getSdrDevices.mockRejectedValueOnce(
      new ApiClientError({ kind: 'api', code: 'api.internal', message: 'x', status: 500, errorClass: 'internal', requestId: 'r' }),
    );
    render(page(h));
    await userEvent.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByTestId('field-mode')).toBeInTheDocument();
    expect(screen.getByTestId('field-view')).toBeInTheDocument();
  });

  it('names the satellite of the running pipeline before the receiver', async () => {
    const h = harness();
    h.api.getSatellites.mockResolvedValue({
      revision: 'r',
      profiles: [{ profile: { id: 'goes-19', name: 'GOES-19', synthetic: false }, effectiveTransmissions: [{ id: 'hrit', frequencyHz: 1_694_100_000, profileFrequencyHz: 1_694_000_000, overridden: false }] }],
      skipped: [],
      ignoredOverrides: [],
      selections: [],
      suggestion: null,
    } as unknown as SatelliteList);
    h.api.getPipelines.mockResolvedValue({
      instances: [
        {
          name: 'goes19-hrit',
          plugin: 'goes-hrit',
          pipeline: 'hrit',
          source: ID,
          satellite: 'goes-19',
          autostart: false,
          state: { name: 'Running', reason: null, since: '2026-11-21T12:00:00.000Z' },
          lastError: null,
        },
      ],
    } as unknown as PipelineList);
    render(page(h));
    await waitFor(() => {
      expect(screen.getByTestId('field-view-subtitle')).toHaveTextContent('GOES-19 · Simulated receiver');
    });
  });

  it('switches to the Point mode with the control of the shell', async () => {
    const onPoint = vi.fn();
    const h = harness();
    render(
      <TestProviders>
        <SignalPage services={h.services} tone={() => null} initialField fieldDevice={NO_BROWSER} onOpenPoint={onPoint} />
      </TestProviders>,
    );
    await screen.findByTestId('field-mode');
    await userEvent.click(screen.getByTestId('field-view-mode-point'));
    expect(onPoint).toHaveBeenCalledTimes(1);
  });

  it.each([
    [5.1, '34%', 'weak', 'WEAK'],
    [5.25, '35%', 'fair', 'FAIR'],
    [9.6, '64%', 'fair', 'FAIR'],
    [9.75, '65%', 'good', 'GOOD'],
    [13.35, '89%', 'good', 'GOOD'],
    [13.5, '90%', 'excellent', 'EXCELLENT'],
  ] as const)('writes the word and colours the gauge at a score of %s dB (%s)', async (snr, percent, kind, word) => {
    render(page(harness({ signal: () => signalOf(null, snr) })));
    await waitFor(() => {
      expect(screen.getByTestId('field-percent')).toHaveTextContent(percent);
    });
    expect(screen.getByTestId('field-word')).toHaveTextContent(word);
    expect(screen.getByTestId('field-word')).toHaveClass(`field-word-${kind}`);
    const fill = screen.getByTestId('field-mode').querySelector('[data-part="fill"]');
    expect(fill).toHaveClass(`field-fill-${kind}`);
    expect(screen.getByRole('meter', { name: 'Signal quality' })).toHaveAttribute('aria-valuetext', `${percent} ${word}`);
  });

  it('marks the thresholds on the arc and the best score of the session, and moves the marks with the thresholds', async () => {
    render(page(harness({ signal: () => signalOf(null, 12) })));
    await waitFor(() => {
      expect(screen.getByTestId('field-percent')).toHaveTextContent('80%');
    });
    const gauge = screen.getByTestId('field-mode').querySelector('svg.field-gauge-svg');
    expect(gauge?.querySelector('[data-mark="fair"]')).toHaveAttribute('data-at', '35');
    expect(gauge?.querySelector('[data-mark="good"]')).toHaveAttribute('data-at', '65');
    expect(gauge?.querySelector('[data-mark="excellent"]')).toHaveAttribute('data-at', '90');
    expect(gauge?.querySelector('[data-part="best"]')).toHaveAttribute('data-at', '80');
    expect(screen.getByTestId('field-best')).toHaveTextContent('Best: 80%');
    // The thresholds are in the sheet; a saved change applies at once to the marks and the word.
    await openOptions();
    await userEvent.clear(screen.getByLabelText('Good from (%)'));
    await userEvent.type(screen.getByLabelText('Good from (%)'), '85');
    await userEvent.clear(screen.getByLabelText('Excellent from (%)'));
    await userEvent.type(screen.getByLabelText('Excellent from (%)'), '95');
    await userEvent.click(screen.getByRole('button', { name: 'Use these thresholds' }));
    expect(gauge?.querySelector('[data-mark="good"]')).toHaveAttribute('data-at', '85');
    expect(screen.getByTestId('field-word')).toHaveTextContent('FAIR');
  });

  it('says rising when the score climbs, and keeps the best of the climb', async () => {
    let poll = 0;
    render(
      page(
        harness({
          signal: () => {
            const snr = Math.min(14, 2 + poll);
            poll += 1;
            return signalOf(null, snr);
          },
        }),
      ),
    );
    await waitFor(
      () => {
        expect(screen.getByTestId('field-trend')).toHaveTextContent('rising');
      },
      { timeout: 8_000 },
    );
    expect(screen.getByTestId('field-best')).not.toHaveTextContent('—');
  }, 12_000);

  it('draws the last minute from one reading a second and holds at most 60 of them, in memory only', async () => {
    // Every read is a new second, and the receiver answers at once: the line fills up and stops at a minute.
    let now = 1_000_000;
    vi.spyOn(Date, 'now').mockImplementation(() => {
      now += 1_000;
      return now;
    });
    const store = vi.spyOn(Storage.prototype, 'setItem');
    render(page(harness({ signal: () => ({ ...signalOf(null, 12), minIntervalMs: 1 }) })));
    await waitFor(
      () => {
        expect(screen.getByTestId('field-minute')).toHaveAttribute('data-readings', '60');
      },
      { timeout: 10_000 },
    );
    expect(screen.getByRole('img', { name: 'Quality over the last minute' })).toBeInTheDocument();
    // Never stored: nothing of the line reaches the browser storage.
    expect(store.mock.calls.filter(([key]) => /minute|reading|history/i.test(key))).toEqual([]);
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(screen.getByTestId('field-minute')).toHaveAttribute('data-readings', '60');
  }, 15_000);

  it('says there are no readings in the last minute before the first one', async () => {
    render(page(harness()));
    expect(await screen.findByRole('img', { name: 'No readings in the last minute yet' })).toBeInTheDocument();
  });

  it('keeps the gain and the record button at the bottom, in the dock, and the options in a sheet', async () => {
    render(page(harness()));
    await ready();
    const dock = screen.getByTestId('field-dock');
    expect(dock).toContainElement(screen.getByTestId('gain-down'));
    expect(dock).toContainElement(screen.getByTestId('gain-up'));
    expect(dock).toContainElement(screen.getByTestId('gain-value'));
    expect(dock).toContainElement(screen.getByTestId('gain-min'));
    expect(dock).toContainElement(screen.getByTestId('field-record'));
    expect(screen.getByTestId('field-mode')).not.toContainElement(screen.getByTestId('field-record'));
    // The sheet is not there until it is asked for, and the defaults are off.
    expect(screen.queryByRole('dialog')).toBeNull();
    const sheet = await openOptions();
    expect(within(sheet).getByRole('switch', { name: /Tone/ })).not.toBeChecked();
    expect(within(sheet).getByRole('switch', { name: /Vibrate/ })).not.toBeChecked();
    expect(within(sheet).getByRole('switch', { name: 'Automatic gain control (AGC)' })).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: 'Full page' })).toBeInTheDocument();
  });

  it('opens and closes the sheet with the focus where the person left it', async () => {
    render(page(harness()));
    await ready();
    const button = screen.getByTestId('field-options');
    button.focus();
    await userEvent.click(button);
    const sheet = screen.getByRole('dialog', { name: 'Options' });
    expect(sheet).toContainElement(document.activeElement as HTMLElement);
    expect(screen.getByTestId('field-view').querySelector<HTMLElement>('.field-view-main')?.inert).toBe(true);
    await userEvent.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByTestId('field-view').querySelector<HTMLElement>('.field-view-main')?.inert).toBe(false);
    expect(button).toHaveFocus();
    await userEvent.click(button);
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(button).toHaveFocus();
  });

  it('chooses the gain stage in the sheet, and the buttons then move that stage', async () => {
    const gain: SdrGainModel = {
      stages: [
        { name: 'lna', scale: { kind: 'decibels', values: { kind: 'list', values: [0, 3.7, 7.7, 12.5, 15.7] } } },
        { name: 'vga', scale: { kind: 'index', max: 15 } },
      ],
      overall: null,
      presets: [],
    };
    const applied: SdrAppliedGain = { stages: [{ stage: 'lna', db: 7.7, index: null }, { stage: 'vga', db: null, index: 5 }] };
    render(page(harness({ gain, applied })));
    await ready();
    expect(screen.getByTestId('gain-value')).toHaveTextContent('7.7 dB');
    // The choice is not on the main view: it is in the sheet.
    expect(screen.queryByLabelText('Stage the buttons change')).toBeNull();
    const sheet = await openOptions();
    await userEvent.selectOptions(within(sheet).getByLabelText('Stage the buttons change'), 'vga');
    await userEvent.click(within(sheet).getByRole('button', { name: 'Close' }));
    expect(screen.getByTestId('gain-value')).toHaveTextContent('5');
    expect(screen.getByTestId('gain-value')).not.toHaveTextContent('dB');
  });

  it('has no accessibility violations with the options sheet open, in either theme', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const view = render(page(harness({ biasTee: true })));
      await ready();
      await openOptions();
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      view.unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
