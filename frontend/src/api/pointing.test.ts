// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { POINTING, POINTING_ELEMENTS, pointingWith } from '../test/pointingFixtures';
import { createApiClient } from './client';
import { ApiClientError } from './errors';
import { isPointing } from './guards';

function clientAnswering(status: number, body: unknown) {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })),
  );
  return { client: createApiClient({ fetch: fetchMock }), fetchMock };
}

const urlOf = (fetchMock: ReturnType<typeof clientAnswering>['fetchMock']) => {
  const [url] = fetchMock.mock.calls[0] ?? [];
  return typeof url === 'string' ? url : '';
};

describe('the pointing request', () => {
  it('asks for the saved target now when no query is given', async () => {
    const { client, fetchMock } = clientAnswering(200, POINTING);
    await expect(client.getPointing()).resolves.toEqual(POINTING);
    expect(urlOf(fetchMock)).toBe('/api/v1/antenna/pointing');
  });

  it('sends the satellite, the UTC time (percent-encoded) and the source', async () => {
    const { client, fetchMock } = clientAnswering(200, POINTING);
    await client.getPointing({ satellite: 'example-geo-1', at: '2026-11-19T12:00:00Z', source: 'orbital' });
    expect(urlOf(fetchMock)).toBe(
      '/api/v1/antenna/pointing?satellite=example-geo-1&at=2026-11-19T12%3A00%3A00Z&source=orbital',
    );
  });

  it('encodes an identifier that needs it', async () => {
    const { client, fetchMock } = clientAnswering(200, POINTING);
    await client.getPointing({ satellite: 'a b&c' });
    expect(urlOf(fetchMock)).toBe('/api/v1/antenna/pointing?satellite=a%20b%26c');
  });

  it('is a GET with no body', async () => {
    const { client, fetchMock } = clientAnswering(200, POINTING);
    await client.getPointing({ satellite: 'x' });
    const [, init] = fetchMock.mock.calls[0] ?? [];
    expect(init?.method ?? 'GET').toBe('GET');
    expect(init?.body).toBeUndefined();
  });

  it('refuses an answer that is not the contract', async () => {
    const { client } = clientAnswering(200, { ...POINTING, elevation: { geometricDeg: 1 } });
    await expect(client.getPointing()).rejects.toBeInstanceOf(ApiClientError);
  });

  it('turns an error body into an error with its code', async () => {
    const { client } = clientAnswering(409, {
      error: { class: 'conflict', code: 'pointing.station_not_registered', message: 'Register the station first.', requestId: 'req-9' },
    });
    await expect(client.getPointing()).rejects.toMatchObject({
      kind: 'api',
      status: 409,
      code: 'pointing.station_not_registered',
      errorClass: 'conflict',
    });
  });
});

describe('the guard of the pointing body', () => {
  it('accepts the shapes of the contract', () => {
    expect(isPointing(POINTING)).toBe(true);
    expect(
      isPointing(
        pointingWith({
          position: { source: 'orbital', nominalLongitudeDeg: null, elements: POINTING_ELEMENTS },
          azimuth: { defined: false, trueDeg: null, magneticDeg: null },
          magneticDeclination: { deg: -21.5, source: 'operator input' },
          skew: { state: 'notApplicable', reason: 'notGeostationary', deg: null, polarization: null },
          warnings: ['pointing.elements_old'],
        }),
      ),
    ).toBe(true);
  });

  it('refuses a changed shape', () => {
    expect(isPointing(null)).toBe(false);
    expect(isPointing({ ...POINTING, rangeKm: '1' })).toBe(false);
    expect(isPointing({ ...POINTING, warnings: [1] })).toBe(false);
    expect(isPointing({ ...POINTING, visibility: { ...POINTING.visibility, state: 'hidden' } })).toBe(false);
    expect(isPointing({ ...POINTING, skew: { ...POINTING.skew, state: 'maybe' } })).toBe(false);
    expect(isPointing({ ...POINTING, skew: { ...POINTING.skew, polarization: 'diagonal' } })).toBe(false);
    expect(isPointing({ ...POINTING, position: { source: 'nominal', nominalLongitudeDeg: null, elements: { noradId: 1 } } })).toBe(false);
    expect(isPointing({ ...POINTING, magneticDeclination: { deg: 'x', source: 'y' } })).toBe(false);
    expect(isPointing({ ...POINTING, azimuth: { defined: 'yes', trueDeg: 1, magneticDeg: null } })).toBe(false);
  });
});
