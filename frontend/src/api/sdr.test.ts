// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import capabilities from '../../../tests/data/api/sdr-capabilities.json';
import devices from '../../../tests/data/api/sdr-devices.json';

import { createApiClient } from './client';
import {
  isSdrCapabilitiesAnswer,
  isSdrDeviceList,
  isSdrDeviceStatus,
  isSdrDevicesChanged,
  isSdrRemoteTest,
  isSdrRescan,
} from './guards';
import { SDR_DEVICES_CHANNEL } from './types';

// The samples in tests/data/api/ are verified by the backend tests (crates/swr-api/tests/sdr.rs):
// both sides test the same contract.

function clientAnswering(body: unknown) {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } }),
    ),
  );
  return { client: createApiClient({ fetch: fetchMock }), fetchMock };
}

describe('the shared samples', () => {
  it('are accepted by the response guards', () => {
    expect(isSdrDeviceList(devices)).toBe(true);
    expect(isSdrCapabilitiesAnswer(capabilities)).toBe(true);
    expect(isSdrRescan({ ...devices, scan: { added: 1, removed: 0, changed: 0, postponedDrivers: [] } })).toBe(true);
    expect(
      isSdrDevicesChanged({ ...devices, event: 'devicesChanged', detected: ['a'], removed: [] }),
    ).toBe(true);
  });

  it('keep what the screen needs: an absent device has no description, an unprobed one no capabilities', () => {
    const absent = devices.devices.find((device) => !device.detected);
    expect(absent?.availability.state).toBe('disconnected');
    expect(absent?.manufacturer).toBeNull();
    expect(capabilities.source).toBe('probed');
    expect(capabilities.capabilities.biasTee.supported).toBe(true);
  });
});

describe('the guards', () => {
  it('refuse a list whose device has an unknown availability state or capabilities state', () => {
    const broken = structuredClone(devices) as unknown as { devices: { availability: { state: string } }[] };
    broken.devices.forEach((device) => {
      device.availability.state = 'busy';
    });
    expect(isSdrDeviceList(broken)).toBe(false);
    const other = structuredClone(devices) as unknown as { devices: { capabilities: string }[] };
    other.devices.forEach((device) => {
      device.capabilities = 'guessed';
    });
    expect(isSdrDeviceList(other)).toBe(false);
  });

  it('refuse a channel message that is not a devicesChanged event', () => {
    expect(isSdrDevicesChanged(devices)).toBe(false);
    expect(isSdrDevicesChanged({ ...devices, event: 'other', detected: [], removed: [] })).toBe(false);
  });

  it('refuse capabilities with a value set of an unknown kind or a missing stage list', () => {
    const answer = structuredClone(capabilities) as unknown as {
      capabilities: { frequencies: { kind: string }; gain: { stages?: unknown } };
    };
    answer.capabilities.frequencies.kind = 'wide';
    expect(isSdrCapabilitiesAnswer(answer)).toBe(false);
    const noStages = structuredClone(capabilities) as unknown as { capabilities: { gain: { stages?: unknown } } };
    delete noStages.capabilities.gain.stages;
    expect(isSdrCapabilitiesAnswer(noStages)).toBe(false);
  });

  it('accept capabilities that were never read', () => {
    expect(
      isSdrCapabilitiesAnswer({ device: 'airspy:sn:A', source: 'unknown', observedAt: null, capabilities: null }),
    ).toBe(true);
  });
});

describe('the client', () => {
  it('names the channel of the device list', () => {
    expect(SDR_DEVICES_CHANNEL).toBe('sdr.devices');
  });

  it('reads the device list', async () => {
    const { client, fetchMock } = clientAnswering(devices);
    const list = await client.getSdrDevices();
    expect(list.devices).toHaveLength(devices.devices.length);
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/sdr/devices');
  });

  it('rescans with a POST and returns the list', async () => {
    const { client, fetchMock } = clientAnswering({
      ...devices,
      scan: { added: 0, removed: 0, changed: 0, postponedDrivers: [] },
    });
    const rescan = await client.rescanSdrDevices();
    expect(rescan.scan.added).toBe(0);
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/sdr/devices/rescan');
    expect(fetchMock.mock.calls[0]?.[1]?.method).toBe('POST');
  });

  it('encodes the identifier of the device in the path of the capabilities and of the probe', async () => {
    const { client, fetchMock } = clientAnswering(capabilities);
    await client.getSdrCapabilities('airspy:sn:A/B');
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/sdr/devices/airspy%3Asn%3AA%2FB/capabilities');
    const probed = await client.probeSdrDevice('airspy:sn:A');
    expect(probed.source).toBe('probed');
    expect(fetchMock.mock.calls[1]?.[0]).toBe('/api/v1/sdr/devices/airspy%3Asn%3AA/probe');
    expect(fetchMock.mock.calls[1]?.[1]?.method).toBe('POST');
  });
});

describe('remote sources (task 283)', () => {
  const remote = {
    sourceId: 'shed',
    name: 'Shed receiver',
    protocol: 'rtltcp',
    host: 'pi.lan',
    port: 1234,
    driverState: 'Available',
    driverReason: null,
    unreachable: null,
    server: { manufacturer: 'rtl_tcp', model: 'R820T (29 gains)', serial: null },
    attempt: 0,
    nextAttemptInMs: null,
  };

  it('accepts a list entry with or without the remote part, and refuses a malformed one', () => {
    const entry = structuredClone(devices.devices[0]);
    expect(isSdrDeviceList({ ...devices, devices: [{ ...entry, remote }] })).toBe(true);
    expect(isSdrDeviceList({ ...devices, devices: [{ ...entry, remote: null }] })).toBe(true);
    expect(isSdrDeviceList({ ...devices, devices: [{ ...entry, remote: { ...remote, port: 'x' } }] })).toBe(false);
    expect(isSdrDeviceList({ ...devices, devices: [{ ...entry, remote: { ...remote, driverState: 'Working' } }] })).toBe(false);
  });

  it('accepts the remote part of a status and the answer of the test', () => {
    const base = { device: 'a', state: { lifecycle: 'streaming', standardState: 'Running', reason: null }, settings: null };
    expect(isSdrDeviceStatus({ ...base, readOnly: true, remote: { nextAttemptInMs: null, receivedBytesPerSecond: 1.5 } })).toBe(true);
    expect(isSdrDeviceStatus({ ...base, readOnly: 'yes' })).toBe(false);
    expect(isSdrDeviceStatus({ ...base, remote: { nextAttemptInMs: 'soon', receivedBytesPerSecond: null } })).toBe(false);
    const test = { sourceId: 'shed', protocol: 'rtltcp', host: 'pi.lan', port: 1234, ok: false, elapsedMs: 3, server: null, reason: { code: 'sdr.connection_refused', message: 'refused' } };
    expect(isSdrRemoteTest(test)).toBe(true);
    expect(isSdrRemoteTest({ ...test, ok: 'no' })).toBe(false);
  });

  it('tests a source with a POST on its identifier', async () => {
    const answer = { sourceId: 'a b', protocol: 'rtltcp', host: 'pi.lan', port: 1234, ok: true, elapsedMs: 5, server: null, reason: null };
    const { client, fetchMock } = clientAnswering(answer);
    const result = await client.testRemoteSource('a b');
    expect(result.ok).toBe(true);
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/sdr/remote-sources/a%20b/test');
    expect(fetchMock.mock.calls[0]?.[1]?.method).toBe('POST');
  });
});
