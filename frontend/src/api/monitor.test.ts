// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import history from '../../../tests/data/api/monitor-history.json';
import snapshot from '../../../tests/data/api/monitor-snapshot.json';
import notFound from '../../../tests/data/api/error-not-found.json';

import { createApiClient } from './client';
import { isMonitorHistory, isMonitorSnapshot } from './guards';

// The samples are verified by the backend tests (crates/swr-api/tests/monitor.rs).

function reply(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function requestedUrl(mock: { mock: { calls: Parameters<typeof fetch>[] } }, call: number): string {
  const input = mock.mock.calls[call]?.[0];
  return typeof input === 'string' ? input : '';
}

describe('the monitoring samples', () => {
  it('are accepted by the guards', () => {
    expect(isMonitorSnapshot(snapshot)).toBe(true);
    expect(isMonitorHistory(history)).toBe(true);
  });

  it('show every provenance, with a value exactly when the measurement is not unavailable', () => {
    const provenances = new Set(snapshot.measurements.map((m) => m.provenance));
    expect(provenances).toEqual(new Set(['measured', 'calculated', 'estimate', 'unavailable']));
    for (const measurement of snapshot.measurements) {
      expect(measurement.value === null).toBe(measurement.provenance === 'unavailable');
    }
  });
});

describe('the monitoring guards', () => {
  const measurement = snapshot.measurements[0];

  it('refuse a value on an unavailable measurement and a missing value on a measured one', () => {
    const base = { ...snapshot };
    expect(
      isMonitorSnapshot({ ...base, measurements: [{ ...measurement, provenance: 'unavailable' }] }),
    ).toBe(false);
    expect(isMonitorSnapshot({ ...base, measurements: [{ ...measurement, value: null }] })).toBe(false);
  });

  it('refuse an unknown provenance, a bad shape and a non-finite number', () => {
    expect(isMonitorSnapshot({ ...snapshot, measurements: [{ ...measurement, provenance: 'guess' }] })).toBe(false);
    expect(isMonitorSnapshot({ ...snapshot, sequence: -1 })).toBe(false);
    expect(isMonitorSnapshot(null)).toBe(false);
    expect(isMonitorSnapshot({ ...snapshot, measurements: [{ ...measurement, value: Number.NaN }] })).toBe(false);
    expect(isMonitorHistory({ ...history, points: [{ time: 1, value: 2 }] })).toBe(false);
    expect(isMonitorHistory({ ...history, capacity: 'many' })).toBe(false);
  });

  it('accept extra fields: the backend only adds fields within a major version', () => {
    expect(isMonitorSnapshot({ ...snapshot, extra: true })).toBe(true);
  });
});

describe('the monitoring requests', () => {
  it('getMonitorSnapshot asks for the snapshot and returns the typed body', async () => {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(200, snapshot)));
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.getMonitorSnapshot()).resolves.toEqual(snapshot);
    expect(requestedUrl(fetchMock, 0)).toBe('/api/v1/monitor/snapshot');
  });

  it('getMonitorHistory encodes the name and returns the history', async () => {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(200, history)));
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.getMonitorHistory('memory.used_percent')).resolves.toEqual(history);
    expect(requestedUrl(fetchMock, 0)).toBe('/api/v1/monitor/history/memory.used_percent');
    await client.getMonitorHistory('a/b');
    expect(requestedUrl(fetchMock, 1)).toBe('/api/v1/monitor/history/a%2Fb');
  });

  it('turns an unknown measurement into the error of the API', async () => {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(404, notFound)));
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.getMonitorHistory('nothing.here')).rejects.toMatchObject({ status: 404 });
  });

  it('refuses a body that is not a snapshot', async () => {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(200, { sequence: 1 })));
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.getMonitorSnapshot()).rejects.toBeDefined();
  });
});
