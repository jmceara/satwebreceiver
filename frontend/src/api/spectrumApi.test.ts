// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { isSdrDeviceStatus, isSdrStatusChanged, isServerMessage, isSignalQualityInfo, isSpectrumInfo } from './guards';

const STATUS = {
  device: 'simulated:sn:demo',
  state: { lifecycle: 'connected', standardState: 'Available', reason: null },
  settings: { frequencyHz: 137_500_000, sampleRateSps: 2_400_000, bandwidthHz: null },
};

const SPECTRUM = {
  device: 'simulated:sn:demo',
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
    windows: ['hann', 'hamming', 'blackman'],
    averageModes: ['off', 'block', 'exponential'],
    averageCountMin: 2,
    averageCountMax: 256,
    averageTimeConstantMinMs: 10,
    averageTimeConstantMaxMs: 60000,
    widthMin: 16,
    widthMax: 8192,
    widthDefault: 1024,
  },
  format: { version: 2, floorDb: -120, stepDb: 0.5 },
  status: { running: true, consumers: 1 },
};

const QUALITY = {
  device: 'simulated:sn:demo',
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
  band: { centerHz: 137_162_500, bandwidthHz: 10_000 },
  measurement: {
    time: '2026-11-15T12:00:00.000Z',
    frameSequence: 12,
    band: { centerHz: 137_162_500, bandwidthHz: 9_765.6, bins: 10 },
    channelPowerDbfs: -12.5,
    noisePowerDbfs: -50.25,
    noiseDensityDbfsHz: -92,
    snrDb: 37.5,
    occupiedBandwidthHz: 8_000,
    level: 'good',
  },
};

function clientAnswering(body: unknown) {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } })),
  );
  return { client: createApiClient({ fetch: fetchMock }), fetchMock };
}

describe('the SDR control and spectrum guards', () => {
  it('accept the status of a configured device and of one that was never configured', () => {
    expect(isSdrDeviceStatus(STATUS)).toBe(true);
    expect(isSdrDeviceStatus({ ...STATUS, settings: null })).toBe(true);
    expect(isSdrStatusChanged({ event: 'statusChanged', devices: [STATUS] })).toBe(true);
    expect(isSdrStatusChanged({ event: 'statusChanged', devices: [] })).toBe(true);
  });

  it('refuse a status whose settings are not numbers', () => {
    expect(isSdrDeviceStatus({ ...STATUS, settings: { ...STATUS.settings, frequencyHz: '137' } })).toBe(false);
    expect(isSdrDeviceStatus({ device: 'x' })).toBe(false);
    expect(isSdrStatusChanged({ event: 'other', devices: [] })).toBe(false);
  });

  it('accept the spectrum resource and refuse one without its limits', () => {
    expect(isSpectrumInfo(SPECTRUM)).toBe(true);
    expect(isSpectrumInfo({ ...SPECTRUM, limits: undefined })).toBe(false);
    expect(isSpectrumInfo({ ...SPECTRUM, config: { ...SPECTRUM.config, fftSize: -1 } })).toBe(false);
  });

  it('accept a subscribed message with a binary id and refuse a damaged one', () => {
    expect(isServerMessage({ type: 'subscribed', id: 'c1', channel: 'spectrum.frames', binaryId: 3 })).toBe(true);
    expect(isServerMessage({ type: 'subscribed', id: 'c1', channel: 'spectrum.frames', binaryId: 'x' })).toBe(false);
    expect(isServerMessage({ type: 'subscribed', id: 'c1', channel: 'sdr.devices' })).toBe(true);
  });
});

describe('the SDR control and spectrum requests', () => {
  it('reads the status of a device, with its identifier encoded', async () => {
    const { client, fetchMock } = clientAnswering(STATUS);
    await expect(client.getSdrDeviceStatus('simulated:sn:demo')).resolves.toEqual(STATUS);
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/sdr/devices/simulated%3Asn%3Ademo/status');
  });

  it('connects with POST and changes settings with PUT and a JSON body', async () => {
    // A command answers with the detail of the device: the device and its status.
    const { client, fetchMock } = clientAnswering({ device: { id: 'd' }, status: STATUS });
    await expect(client.connectSdrDevice('d')).resolves.toEqual(STATUS);
    await expect(client.changeSdrSettings('d', { frequencyHz: 137_912_500 })).resolves.toEqual(STATUS);
    const [connect, change] = fetchMock.mock.calls;
    expect(connect?.[0]).toBe('/api/v1/sdr/devices/d/connect');
    expect(connect?.[1]?.method).toBe('POST');
    expect(change?.[0]).toBe('/api/v1/sdr/devices/d/settings');
    expect(change?.[1]?.method).toBe('PUT');
    expect(change?.[1]?.body).toBe('{"frequencyHz":137912500}');
  });

  it('disconnects with POST and answers with the status, and sends the Bias-T decision in the settings', async () => {
    const { client, fetchMock } = clientAnswering({ device: { id: 'd' }, status: STATUS });
    await expect(client.disconnectSdrDevice('simulated:sn:demo')).resolves.toEqual(STATUS);
    await client.changeSdrSettings('d', { biasTee: true });
    const [disconnect, change] = fetchMock.mock.calls;
    expect(disconnect?.[0]).toBe('/api/v1/sdr/devices/simulated%3Asn%3Ademo/disconnect');
    expect(disconnect?.[1]?.method).toBe('POST');
    expect(change?.[1]?.body).toBe('{"biasTee":true}');
  });

  it('reads and changes the spectrum configuration', async () => {
    const { client, fetchMock } = clientAnswering(SPECTRUM);
    await client.getSpectrum('d');
    await client.changeSpectrum('d', { fftSize: 4096 });
    const [read, change] = fetchMock.mock.calls;
    expect(read?.[0]).toBe('/api/v1/sdr/devices/d/spectrum');
    expect(change?.[1]?.method).toBe('PUT');
    expect(change?.[1]?.body).toBe('{"fftSize":4096}');
  });

  it('reads, selects and clears the band of the signal quality', async () => {
    const { client, fetchMock } = clientAnswering(QUALITY);
    await expect(client.getSignalQuality('d')).resolves.toEqual(QUALITY);
    await client.setQualityBand('d', { centerHz: 137_162_500, bandwidthHz: 10_000 });
    await client.clearQualityBand('d');
    const [read, set, clear] = fetchMock.mock.calls;
    expect(read?.[0]).toBe('/api/v1/sdr/devices/d/signal-quality');
    expect(set?.[1]?.method).toBe('PUT');
    expect(set?.[1]?.body).toBe('{"centerHz":137162500,"bandwidthHz":10000}');
    expect(clear?.[1]?.method).toBe('DELETE');
  });

  it('accepts the quality resource with or without a band and a measurement, and refuses a damaged one', () => {
    expect(isSignalQualityInfo(QUALITY)).toBe(true);
    expect(isSignalQualityInfo({ ...QUALITY, band: null, measurement: null })).toBe(true);
    expect(isSignalQualityInfo({ ...QUALITY, measurement: { ...QUALITY.measurement, occupiedBandwidthHz: null } })).toBe(true);
    expect(isSignalQualityInfo({ ...QUALITY, measurement: { ...QUALITY.measurement, level: 'perfect' } })).toBe(false);
    expect(isSignalQualityInfo({ ...QUALITY, measurement: { ...QUALITY.measurement, snrDb: 'high' } })).toBe(false);
    expect(isSignalQualityInfo({ ...QUALITY, thresholds: null })).toBe(false);
    expect(isSignalQualityInfo({ device: 'd' })).toBe(false);
    expect(isSignalQualityInfo(null)).toBe(false);
  });
});
