// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { isSdrDeviceStatus, isSdrStatusChanged, isServerMessage, isSpectrumInfo } from './guards';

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

  it('reads and changes the spectrum configuration', async () => {
    const { client, fetchMock } = clientAnswering(SPECTRUM);
    await client.getSpectrum('d');
    await client.changeSpectrum('d', { fftSize: 4096 });
    const [read, change] = fetchMock.mock.calls;
    expect(read?.[0]).toBe('/api/v1/sdr/devices/d/spectrum');
    expect(change?.[1]?.method).toBe('PUT');
    expect(change?.[1]?.body).toBe('{"fftSize":4096}');
  });
});
