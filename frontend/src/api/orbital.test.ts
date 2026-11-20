// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { ApiClientError } from './errors';

const REPORT = {
  trigger: 'manual',
  startedAt: '2026-11-19T12:00:00Z',
  finishedAt: '2026-11-19T12:00:05Z',
  requests: 1,
  stored: [],
  ignored: 0,
  errors: [],
  rejected: [],
};

function clientAnswering(status: number, body: unknown) {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })),
  );
  return { client: createApiClient({ fetch: fetchMock }), fetchMock };
}

const lastRequest = (fetchMock: ReturnType<typeof clientAnswering>['fetchMock']) => {
  const [url, init] = fetchMock.mock.calls[0] ?? [];
  return { url: typeof url === 'string' ? url : '', init: init ?? {} };
};

describe('the orbital data requests', () => {
  it('refreshes with a POST and no body', async () => {
    const { client, fetchMock } = clientAnswering(200, REPORT);
    await expect(client.refreshOrbital()).resolves.toEqual(REPORT);
    const { url, init } = lastRequest(fetchMock);
    expect(url).toBe('/api/v1/antenna/orbital/refresh');
    expect(init.method).toBe('POST');
    expect(init.body).toBeUndefined();
  });

  it('uploads the format and the text as JSON', async () => {
    const { client, fetchMock } = clientAnswering(200, { stored: [], ignored: 0, rejected: [] });
    await client.uploadOrbital({ format: 'tle', text: 'ISS\n1 2\n2 3' });
    const { url, init } = lastRequest(fetchMock);
    expect(url).toBe('/api/v1/antenna/orbital/upload');
    expect(init.method).toBe('POST');
    expect(JSON.parse(init.body as string)).toEqual({ format: 'tle', text: 'ISS\n1 2\n2 3' });
  });

  it('asks for a position now, or at a UTC time', async () => {
    const position = {
      noradId: 25544,
      name: null,
      time: '2026-11-19T12:00:00Z',
      epoch: '2026-11-19T00:00:00Z',
      offsetSeconds: 43_200,
      ageState: 'fresh',
      warnAfterDays: 7,
      source: 'upload',
      fetchedAt: '2026-11-19T01:00:00Z',
      eci: { xKm: 1, yKm: 2, zKm: 3 },
      eciVelocityKmS: { xKm: 1, yKm: 2, zKm: 3 },
      ecef: { xKm: 1, yKm: 2, zKm: 3 },
      latitudeDeg: 1,
      longitudeDeg: 2,
      altitudeKm: 3,
    };
    const now = clientAnswering(200, position);
    await now.client.getOrbitalPosition(25544);
    expect(lastRequest(now.fetchMock).url).toBe('/api/v1/antenna/orbital/25544/position');
    const at = clientAnswering(200, position);
    await at.client.getOrbitalPosition(25544, '2026-11-19T12:00:00Z');
    expect(lastRequest(at.fetchMock).url).toBe('/api/v1/antenna/orbital/25544/position?at=2026-11-19T12%3A00%3A00Z');
  });

  it('deletes by catalog number', async () => {
    const { client, fetchMock } = clientAnswering(200, { noradId: 25544 });
    await expect(client.deleteOrbital(25544)).resolves.toEqual({ noradId: 25544 });
    const { url, init } = lastRequest(fetchMock);
    expect(url).toBe('/api/v1/antenna/orbital/25544');
    expect(init.method).toBe('DELETE');
  });

  it('refuses an answer that is not the contract', async () => {
    const { client } = clientAnswering(200, { fetch: {}, satellites: [], other: [] });
    await expect(client.getOrbital()).rejects.toBeInstanceOf(ApiClientError);
  });

  it('saves the antenna section with the revision in If-Match', async () => {
    const { client, fetchMock } = clientAnswering(200, { revision: 'r2', changedSections: ['antenna'], restartPending: [], warnings: [] });
    await client.saveConfigSection('antenna', { orbitalData: { enabled: true } }, 'r1');
    const { url, init } = lastRequest(fetchMock);
    expect(url).toBe('/api/v1/config/sections/antenna');
    expect(init.method).toBe('PUT');
    expect((init.headers as Record<string, string>)['If-Match']).toBe('"r1"');
    expect(JSON.parse(init.body as string)).toEqual({ orbitalData: { enabled: true } });
  });
});
