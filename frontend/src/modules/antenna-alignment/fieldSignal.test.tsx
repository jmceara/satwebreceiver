// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type {
  AlignmentEntry,
  AlignmentEntryRequest,
  AlignmentSignal,
  SatelliteList,
  SdrAppliedGain,
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrDevice,
  SdrDeviceStatus,
  SdrGainModel,
  SdrSettingsRequest,
  SignalQualityInfo,
} from '../../api/types';
import { signalOf } from '../../test/alignmentFixtures';
import { TestProviders } from '../../test/providers';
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

function device(owner: { pipeline: string } | null = null): SdrDevice {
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
    availability: { state: 'owned', lifecycle: 'streaming', standardState: 'Running', reason: null, owner },
    capabilities: 'live',
  };
}

function capabilities(gain: SdrGainModel, gainWhileStreaming = true): SdrCapabilities {
  return {
    revision: 1,
    frequencies: { kind: 'ranges', ranges: [{ min: 1, max: 2, step: null }] },
    sampleRates: { kind: 'list', values: [1] },
    bandwidths: null,
    gain,
    agcModes: ['auto'],
    biasTee: { supported: false, readback: null, voltageMv: null, maxCurrentMa: null, limitations: [] },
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
  readonly owner?: { pipeline: string } | null;
  /** The signal of each poll. */
  readonly signal?: () => AlignmentSignal;
  /** What the device applies for a request (its resolution); the request itself by default. */
  readonly resolve?: (requested: number) => number;
}

function harness(options: Options = {}) {
  const state: { gain: SdrAppliedGain; agc: string | null } = { gain: options.applied ?? { overallDb: 30 }, agc: options.agc ?? null };
  const statusOf = (): SdrDeviceStatus => ({
    device: ID,
    state: { lifecycle: 'streaming', standardState: 'Running', reason: null },
    settings: { frequencyHz: 1_694_100_000, sampleRateSps: 2_400_000, bandwidthHz: null, gain: state.gain, agc: { mode: state.agc } },
  });
  const answer: SdrCapabilitiesAnswer = {
    device: ID,
    source: 'live',
    observedAt: null,
    capabilities: capabilities(options.gain ?? STEPPED, options.gainWhileStreaming ?? true),
  };
  const api = {
    getSdrDevices: vi.fn(() => Promise.resolve({ revision: 1, lastScan: null, scanIntervalSeconds: 3, devices: [device(options.owner ?? null)], drivers: [] })),
    rescanSdrDevices: vi.fn(),
    getSdrCapabilities: vi.fn(() => Promise.resolve(answer)),
    probeSdrDevice: vi.fn(),
    getSatellites: vi.fn(() => Promise.resolve(NO_SATELLITES)),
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
    expect(screen.getByTestId('field-wake')).toHaveTextContent(/cannot keep the screen on/);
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

  it('keeps the screen on and vibrates only when switched on and the word improves', async () => {
    const release = vi.fn(() => Promise.resolve());
    const vibrate = vi.fn();
    const browser: FieldDevice = { wakeLock: vi.fn(() => Promise.resolve({ release })), vibrate };
    const h = harness();
    const view = render(page(h, undefined, browser));
    await waitFor(() => {
      expect(screen.getByTestId('field-wake')).toHaveTextContent('The screen stays on');
    });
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

  it('returns to the full page', async () => {
    render(page(harness()));
    await userEvent.click(await screen.findByRole('button', { name: 'Full page' }));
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
