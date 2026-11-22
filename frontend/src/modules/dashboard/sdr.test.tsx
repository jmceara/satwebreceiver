// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import type { SdrDevice, SdrDeviceList, SdrDeviceStatus, SignalQualityInfo } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { TestProviders } from '../../test/providers';
import { SdrBlock, type SdrBlockServices } from './SdrBlock';

const NOW = '2026-11-15T12:00:00.000Z';

function device(id: string, lifecycle: string, extra: Partial<SdrDevice> = {}): SdrDevice {
  const open = lifecycle === 'connected' || lifecycle === 'streaming';
  return {
    id,
    driver: 'rtlsdr',
    manufacturer: 'Realtek',
    model: `RTL ${id}`,
    serial: '****0001',
    firmware: null,
    simulated: false,
    stableIdentifier: true,
    detected: true,
    configured: true,
    availability: {
      state: open ? 'owned' : 'free',
      lifecycle,
      standardState: open ? 'Running' : 'Available',
      reason: null,
      owner: null,
    },
    capabilities: 'live',
    ...extra,
  };
}

function status(id: string, extra: Partial<SdrDeviceStatus> = {}): SdrDeviceStatus {
  return {
    device: id,
    state: { lifecycle: 'streaming', standardState: 'Running', reason: null },
    settings: { frequencyHz: 137_500_000, sampleRateSps: 2_400_000, bandwidthHz: null, gain: { overallDb: 20 }, agc: { mode: null } },
    biasTee: { support: 'supported', enabled: true, provenance: 'read_back', storedChoice: true },
    sampleLoss: [{ origin: 'detectedByDriver', events: 2, samples: 4096 }],
    ...extra,
  };
}

function quality(snrDb: number | null): SignalQualityInfo {
  return {
    device: 'sdr0',
    provenance: 'calculated',
    method: 'spectrum',
    thresholds: { weakSnrDb: 3, usableSnrDb: 6, goodSnrDb: 12, occupiedMinSnrDb: 6, occupiedFraction: 0.9, noiseCutDb: 3, minBandBins: 3 },
    band: null,
    measurement:
      snrDb === null
        ? null
        : {
            time: NOW,
            frameSequence: 1,
            band: { centerHz: 137_500_000, bandwidthHz: 40_000, bins: 20 },
            channelPowerDbfs: -30,
            noisePowerDbfs: -50,
            noiseDensityDbfsHz: -90,
            snrDb,
            occupiedBandwidthHz: null,
            level: 'good',
          },
  };
}

function services(devices: SdrDevice[], statuses: Record<string, SdrDeviceStatus>, snr: number | null = null): SdrBlockServices {
  const list: SdrDeviceList = { revision: 1, lastScan: NOW, scanIntervalSeconds: 3, devices, drivers: [] };
  return {
    api: {
      getSdrDevices: () => Promise.resolve(list),
      rescanSdrDevices: vi.fn(),
      getSdrCapabilities: vi.fn(),
      probeSdrDevice: vi.fn(),
      getSdrDeviceStatus: (id: string) => Promise.resolve(statuses[id] as SdrDeviceStatus),
      getSignalQuality: () => Promise.resolve(quality(snr)),
    },
    socket: { subscribe: () => () => undefined },
  };
}

async function settle() {
  await act(async () => {
    for (let i = 0; i < 6; i += 1) await Promise.resolve();
  });
}

async function show(s: SdrBlockServices, language?: 'en' | 'pt-BR') {
  render(
    <TestProviders language={language}>
      <MemoryRouter>
        <SdrBlock services={s} />
      </MemoryRouter>
    </TestProviders>,
  );
  await settle();
}

const tile = (label: string) => {
  const element = screen.getByText(label).closest('.stat');
  if (!(element instanceof HTMLElement)) throw new Error(`No tile ${label}`);
  return element;
};

describe('Dashboard SDR block', () => {
  it('says so, with a link, when there is no device', async () => {
    await show(services([], {}));
    expect(screen.getByText(/No SDR device was detected/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the SDR Manager' })).toHaveAttribute('href', '/sdr-manager');
  });

  it('shows the real values of a streaming device, the SNR as calculated', async () => {
    await show(services([device('sdr0', 'streaming')], { sdr0: status('sdr0') }, 14.2));
    expect(tile('Device')).toHaveTextContent('RTL sdr0');
    expect(tile('Manufacturer')).toHaveTextContent('Realtek');
    expect(tile('Reception state')).toHaveTextContent('Running');
    expect(tile('Frequency')).toHaveTextContent('137,500,000 Hz');
    expect(tile('Sample rate')).toHaveTextContent('2,400,000 S/s');
    expect(tile('Gain')).toHaveTextContent('20 dB');
    expect(tile('AGC')).toHaveTextContent('Off');
    expect(tile('Bias-T')).toHaveTextContent('On');
    expect(tile('Sample loss')).toHaveTextContent('4,096 samples');
    expect(tile('Signal quality')).toHaveTextContent('Good');
    expect(tile('RSSI')).toHaveTextContent('Not Implemented');
    expect(screen.getByRole('meter', { name: /SNR/ })).toBeInTheDocument();
    expect(screen.getAllByText(/Calculated from the spectrum/).length).toBeGreaterThan(0);
  });

  it('shows the input level and the MER of the running pipeline when no band is measured', async () => {
    const s = services([device('sdr0', 'streaming')], { sdr0: status('sdr0') }, null);
    const measurement = (name: string, value: number) => ({ name, unit: '', value, provenance: 'calculated', sampledAt: null, thresholds: null });
    const withMonitor: SdrBlockServices = {
      ...s,
      api: {
        ...s.api,
        getMonitorSnapshot: () =>
          Promise.resolve({
            sequence: 1,
            time: '2026-11-22T12:00:00Z',
            degradationLevel: 'normal',
            measurements: [measurement('pipeline.signal_level_dbfs', -31.5), measurement('pipeline.mer_db', 9.5)],
          } as never),
      },
    };
    await show(withMonitor);
    expect(tile('RSSI')).toHaveTextContent('-31.5 dBFS');
    expect(screen.getByRole('meter', { name: /SNR/ })).toBeInTheDocument();
    expect(screen.getByText(/modulation error ratio of the running pipeline/)).toBeInTheDocument();
  });

  it('shows a dash for the quality and says no band is measured while nothing was measured', async () => {
    await show(services([device('sdr0', 'connected')], { sdr0: status('sdr0') }, null));
    expect(tile('Signal quality')).toHaveTextContent('—');
    expect(screen.getByText(/select one in the Spectrum Analyzer/)).toBeInTheDocument();
  });

  it('shows no invented value for a device that is not open', async () => {
    await show(
      services([device('sdr0', 'detected')], {
        sdr0: status('sdr0', { settings: null, state: { lifecycle: 'detected', standardState: 'Available', reason: null } }),
      }),
    );
    expect(tile('Frequency')).toHaveTextContent('—');
    expect(tile('Gain')).toHaveTextContent('—');
    expect(tile('Sample loss')).toHaveTextContent('—');
    expect(screen.queryByText('RSSI')).toBeNull();
    expect(screen.queryByRole('meter')).toBeNull();
  });

  it('marks what the receiver does not support', async () => {
    await show(
      services([device('sdr0', 'streaming')], {
        sdr0: status('sdr0', {
          biasTee: { support: 'unsupported', enabled: null, provenance: null, storedChoice: null },
          sampleLoss: null,
        }),
      }),
    );
    expect(tile('Bias-T')).toHaveTextContent('Unsupported');
    expect(tile('Sample loss')).toHaveTextContent('Unsupported');
  });

  it('prefers the open device and lets the operator pick another', async () => {
    await show(
      services([device('a', 'detected'), device('b', 'streaming')], {
        a: status('a', { settings: null }),
        b: status('b'),
      }),
    );
    expect(tile('Device')).toHaveTextContent('RTL b');
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'a' } });
    await settle();
    expect(tile('Device')).toHaveTextContent('RTL a');
  });

  it('is in Brazilian Portuguese', async () => {
    await show(services([device('sdr0', 'streaming')], { sdr0: status('sdr0') }), 'pt-BR');
    expect(tile('Frequência')).toHaveTextContent('137.500.000 Hz');
    expect(tile('Fabricante')).toHaveTextContent('Realtek');
  });

  it('has Portuguese texts for every SDR key', () => {
    for (const key of CATALOGS.en.keys()) {
      if (key.startsWith('dashboard.sdr')) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
    }
  });
});

describe('Dashboard SDR block: remote sources', () => {
  const REMOTE = 'rtltcp:net:shed';
  const remoteDevice = (lifecycle: string, extra: Partial<SdrDevice> = {}) =>
    device(REMOTE, lifecycle, {
      driver: 'rtltcp',
      manufacturer: '',
      model: '',
      serial: null,
      configured: false,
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
      },
      ...extra,
    });

  it('names the source, says where it is and shows the measured data rate', async () => {
    await show(
      services(
        [remoteDevice('streaming')],
        { [REMOTE]: status(REMOTE, { remote: { nextAttemptInMs: null, receivedBytesPerSecond: 4_800_000 } }) },
      ),
    );
    expect(within(tile('Device')).getByText('Shed receiver')).toBeInTheDocument();
    expect(within(tile('Device')).getByText('Remote · rtl_tcp')).toBeInTheDocument();
    expect(within(tile('Reception state')).getByText('pi.lan:1234', { exact: false })).toBeInTheDocument();
    expect(within(tile('Data received')).getByText('38.4 Mbit/s')).toBeInTheDocument();
  });

  it('shows a source that is reconnecting with the attempt and why, and no data rate', async () => {
    await show(
      services(
        [
          remoteDevice('reconnecting', {
            availability: {
              state: 'owned',
              lifecycle: 'reconnecting',
              standardState: 'Warning',
              reason: { code: 'sdr.connection_timeout', message: 'timeout' },
              owner: null,
            },
            remote: {
              sourceId: 'shed',
              name: 'Shed receiver',
              protocol: 'rtltcp',
              host: 'pi.lan',
              port: 1234,
              driverState: 'Available',
              driverReason: null,
              unreachable: { code: 'sdr.connection_timeout', message: 'timeout' },
              server: null,
              attempt: 2,
              nextAttemptInMs: 4000,
            },
          }),
        ],
        { [REMOTE]: status(REMOTE, { state: { lifecycle: 'reconnecting', standardState: 'Warning', reason: null }, settings: null }) },
      ),
    );
    const state = tile('Reception state');
    expect(within(state).getByText('Reconnecting: attempt 2, next try in 4 s.')).toBeInTheDocument();
    expect(within(state).getByText('Last failure: The server did not answer in time.')).toBeInTheDocument();
    expect(screen.queryByText('Data received')).toBeNull();
  });

  it('marks a read-only SpyServer', async () => {
    await show(
      services([remoteDevice('streaming')], { [REMOTE]: status(REMOTE, { readOnly: true }) }),
    );
    expect(screen.getByText('Read only')).toBeInTheDocument();
  });
});
