// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { ApiClientError } from './errors';
import { canonicalLayers, getOverlay, isMapOverlay, overlayFailure, overlayPath, type MapOverlay } from './overlay';

const ID = 'ab'.repeat(16);
const CREDIT = 'Natural Earth, public domain (naturalearthdata.com), 1:50 000 000, version 5.1.1';

/** The answer of the server for a full disk with the three layers (a few lines, the shape of the real answer). */
const georeferenced = (changes: Record<string, unknown> = {}) => ({
  id: ID,
  georeferenced: true,
  widthPx: 5424,
  heightPx: 5424,
  gridStepDegrees: 10,
  credit: CREDIT,
  layers: [
    {
      id: 'borders',
      lines: [
        [100.5, 200, 110, 210.5, 120, 220],
        [3000, 3000, 3010, 3020],
      ],
    },
    { id: 'states', lines: [[500, 600, 510, 610]] },
    { id: 'grid', lines: [[0, 0, 5424, 5424]] },
  ],
  ...changes,
});

const unreferenced = (changes: Record<string, unknown> = {}) => ({
  id: ID,
  georeferenced: false,
  reason: 'the image has no navigation record',
  credit: CREDIT,
  layers: [],
  ...changes,
});

describe('the guard of the map layers', () => {
  it('accepts the answer for an image with a navigation, in any number of layers', () => {
    expect(isMapOverlay(georeferenced())).toBe(true);
    expect(isMapOverlay(georeferenced({ layers: [] }))).toBe(true);
    expect(isMapOverlay(georeferenced({ layers: [{ id: 'borders', lines: [] }] }))).toBe(true);
  });

  it('accepts the answer for an image that cannot be projected: a reason, no size and no layer', () => {
    expect(isMapOverlay(unreferenced())).toBe(true);
  });

  it.each([
    ['not an object', null],
    ['an array', []],
    ['no identifier', georeferenced({ id: undefined })],
    ['no credit', georeferenced({ credit: undefined })],
    ['a flag that is not a boolean', georeferenced({ georeferenced: 'yes' })],
    ['no size', georeferenced({ widthPx: undefined })],
    ['a size of zero', georeferenced({ heightPx: 0 })],
    ['a size with a fraction', georeferenced({ widthPx: 10.5 })],
    ['a spacing of 0', georeferenced({ gridStepDegrees: 0 })],
    ['a spacing of 31', georeferenced({ gridStepDegrees: 31 })],
    ['a spacing with a fraction', georeferenced({ gridStepDegrees: 7.5 })],
    ['no spacing', georeferenced({ gridStepDegrees: undefined })],
    ['layers that are not a list', georeferenced({ layers: {} })],
    ['a layer the server does not draw', georeferenced({ layers: [{ id: 'rivers', lines: [] }] })],
    [
      'a layer answered twice',
      georeferenced({
        layers: [
          { id: 'borders', lines: [] },
          { id: 'borders', lines: [] },
        ],
      }),
    ],
    ['a layer without lines', georeferenced({ layers: [{ id: 'borders' }] })],
    ['a line with an odd number of coordinates', georeferenced({ layers: [{ id: 'borders', lines: [[1, 2, 3]] }] })],
    ['a line of one point', georeferenced({ layers: [{ id: 'borders', lines: [[1, 2]] }] })],
    ['a line that is not a list', georeferenced({ layers: [{ id: 'borders', lines: ['1,2,3,4'] }] })],
    ['a coordinate that is not a number', georeferenced({ layers: [{ id: 'borders', lines: [[1, 2, '3', 4]] }] })],
    ['a coordinate that is not finite', georeferenced({ layers: [{ id: 'borders', lines: [[1, 2, Number.NaN, 4]] }] })],
    ['a reason that is not text', unreferenced({ reason: 7 })],
    ['no reason', unreferenced({ reason: undefined })],
    ['layers with a reason', unreferenced({ layers: [{ id: 'borders', lines: [] }] })],
    ['a size with a reason', unreferenced({ widthPx: 10, heightPx: 10 })],
  ])('refuses %s', (_name, body) => {
    expect(isMapOverlay(body)).toBe(false);
  });
});

describe('the request of the map layers', () => {
  it('writes the layers as a comma list in the order of the server, once each, and the spacing', () => {
    expect(overlayPath(ID, ['borders'], 10)).toBe(`/api/v1/products/${ID}/overlay?layers=borders&gridStep=10`);
    expect(overlayPath(ID, ['grid', 'borders', 'states', 'borders'], 15)).toBe(
      `/api/v1/products/${ID}/overlay?layers=borders,states,grid&gridStep=15`,
    );
    expect(canonicalLayers(['grid', 'states'])).toEqual(['states', 'grid']);
  });

  it('encodes the identifier and never sends a fraction as the spacing', () => {
    expect(overlayPath('a/b c', ['states'], 5.9)).toBe('/api/v1/products/a%2Fb%20c/overlay?layers=states&gridStep=5');
  });

  it('goes through the client with the guard and the options, and returns what the server answered', async () => {
    const answer: MapOverlay = georeferenced() as unknown as MapOverlay;
    const request = vi.fn(() => Promise.resolve(answer));
    const signal = new AbortController().signal;
    await expect(getOverlay({ request } as never, ID, ['states', 'grid'], 30, { signal })).resolves.toBe(answer);
    expect(request).toHaveBeenCalledWith(`/api/v1/products/${ID}/overlay?layers=states,grid&gridStep=30`, isMapOverlay, { signal });
  });

  it('asks a 10 degree graticule when no spacing is given', async () => {
    const request = vi.fn(() => Promise.resolve(georeferenced()));
    await getOverlay({ request } as never, ID, ['borders']);
    expect(request).toHaveBeenCalledWith(`/api/v1/products/${ID}/overlay?layers=borders&gridStep=10`, isMapOverlay, undefined);
  });

  it('reads a real answer through the client, and a body that fails the guard is a malformed answer', async () => {
    const answering = (body: unknown) =>
      createApiClient({
        fetch: vi.fn<typeof fetch>(() =>
          Promise.resolve(new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } })),
        ),
      });
    const ok = await getOverlay(answering(georeferenced()), ID, ['borders', 'states', 'grid']);
    expect(ok.georeferenced).toBe(true);
    expect(ok.layers.map((layer) => layer.id)).toEqual(['borders', 'states', 'grid']);
    const no = await getOverlay(answering(unreferenced()), ID, ['borders']);
    expect(no).toMatchObject({ georeferenced: false, reason: 'the image has no navigation record', layers: [] });
    await expect(getOverlay(answering(georeferenced({ gridStepDegrees: 99 })), ID, ['borders'])).rejects.toMatchObject({
      kind: 'malformed',
    });
  });
});

describe('the errors of the map layers', () => {
  const failing = (status: number, code: string, errorClass: string) =>
    createApiClient({
      fetch: vi.fn<typeof fetch>(() =>
        Promise.resolve(
          new Response(
            JSON.stringify({ error: { class: errorClass, code, message: 'm', requestId: 'r', fields: [{ field: 'layers', code, message: 'm' }] } }),
            {
              status,
              headers: { 'Content-Type': 'application/json' },
            },
          ),
        ),
      ),
    });

  it.each([
    [404, 'image.not_an_image', 'not_found', 'notAnImage'],
    [400, 'image.invalid_layers', 'invalid_input', 'refused'],
    [400, 'image.invalid_grid_step', 'invalid_input', 'refused'],
    [400, 'image.unknown_parameter', 'invalid_input', 'refused'],
    [500, 'api.internal', 'internal', 'failed'],
  ] as const)('map %i %s to %s', async (status, code, errorClass, failure) => {
    const error = await getOverlay(failing(status, code, errorClass), ID, ['borders']).catch((caught: unknown) => caught);
    expect(error).toBeInstanceOf(ApiClientError);
    expect(overlayFailure(error)).toBe(failure);
  });

  it('count a failure that is not an API answer as a plain failure', () => {
    expect(overlayFailure(new Error('x'))).toBe('failed');
    expect(overlayFailure(undefined)).toBe('failed');
  });
});
