// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { ApiClientError } from './errors';
import { isOperationList, previewEnhancement } from './enhancement';
import {
  deleteImageTable,
  fetchImageTables,
  importImageTable,
  isImageTables,
  isImportedTable,
  isImportedTables,
  type ImageTables,
  type ImportedTable,
} from './imageTables';

// Synthetic answers of the shape of the API (the contract is crates/swr-api/tests/image_tables.rs and enhance.rs).
const CREDIT = { source: 'Goestools', author: 'Pieter Noordhuis', license: 'MIT', url: 'https://example.org/goestools', note: '' };

const IMPORTED: ImportedTable = {
  id: 'ir-mine',
  kind: 'gradient',
  name: 'IR mine',
  unit: 'K',
  definition: 'unit K\nstop 178 #ffffff\nstop 333 #000000\n',
  entries: 2,
  range: { min: 178, max: 333 },
  transparent: false,
  format: 'text',
  createdAt: '2026-11-18T10:00:00.000Z',
};

const TABLES: ImageTables = {
  builtin: [
    {
      id: 'ir-gray',
      kind: 'gradient',
      title: 'Infrared gray',
      description: 'A gray ramp.',
      unit: 'K',
      range: { min: 178, max: 333 },
      transparent: false,
      credit: CREDIT,
    },
    { id: 'identity', kind: 'lut', title: 'Identity', description: '', unit: '', range: null, transparent: false, credit: CREDIT },
  ],
  imported: [IMPORTED],
  limits: { maxBytes: 65_536, maxStrip: 4096, maxImported: 32, maxTextBytes: 8192, maxName: 64 },
};

const reply = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

describe('the operation descriptors with a text parameter and a colour result', () => {
  const operation = (channels: unknown, parameters: unknown[]) => ({
    operations: [{ id: 'gradient', version: 1, bitDepth: 'eight', channels, parameters }],
    maxSteps: 16,
    minPreviewSide: 64,
    maxPreviewSide: 2048,
  });
  const preset = { name: 'preset', type: 'choice', options: ['custom', 'ir-gray'], default: 'ir-gray', unit: '' };
  const custom = { name: 'custom', type: 'text', maxLength: 8192, unit: '' };

  it('accepts a text descriptor and the channels value grayToColor', () => {
    expect(isOperationList(operation('grayToColor', [preset, custom]))).toBe(true);
    expect(isOperationList(operation('gray', [preset, custom]))).toBe(true);
  });

  it('rejects a text descriptor without a limit, with a bad limit or without a name', () => {
    expect(isOperationList(operation('gray', [{ name: 'custom', type: 'text', unit: '' }]))).toBe(false);
    expect(isOperationList(operation('gray', [{ name: 'custom', type: 'text', maxLength: '8192', unit: '' }]))).toBe(false);
    expect(isOperationList(operation('gray', [{ name: 'custom', type: 'text', maxLength: 0, unit: '' }]))).toBe(false);
    expect(isOperationList(operation('gray', [{ type: 'text', maxLength: 8, unit: '' }]))).toBe(false);
  });

  it('rejects a channels value the screen does not know and a type it does not know', () => {
    expect(isOperationList(operation('rgb', [preset]))).toBe(false);
    expect(isOperationList(operation(3, [preset]))).toBe(false);
    expect(isOperationList(operation('gray', [{ name: 'x', type: 'color', unit: '' }]))).toBe(false);
  });
});

describe('the channel count of a preview', () => {
  const answer = (headers: Record<string, string>) =>
    previewEnhancement('p', [], 1024, new AbortController().signal, () =>
      Promise.resolve(new Response(new Uint8Array([1]), { headers: { 'Content-Type': 'image/png', ...headers } })),
    );

  it('is read from X-Image-Channels', async () => {
    const result = await answer({ 'X-Image-Channels': '3' });
    expect(result.ok && result.meta.channels).toBe(3);
    const withAlpha = await answer({ 'X-Image-Channels': '4' });
    expect(withAlpha.ok && withAlpha.meta.channels).toBe(4);
  });

  it('is 1 (gray) when the server does not say', async () => {
    const result = await answer({});
    expect(result.ok && result.meta.channels).toBe(1);
  });
});

describe('the guards of the image tables', () => {
  it('accept the catalog, an imported table and the answer of an import', () => {
    expect(isImageTables(TABLES)).toBe(true);
    expect(isImportedTable(IMPORTED)).toBe(true);
    expect(isImportedTables({ items: [IMPORTED, { ...IMPORTED, id: 'b', range: null }] })).toBe(true);
  });

  it('reject a catalog with a malformed entry or without limits', () => {
    expect(isImageTables({ ...TABLES, limits: undefined })).toBe(false);
    expect(isImageTables({ ...TABLES, limits: { ...TABLES.limits, maxBytes: -1 } })).toBe(false);
    expect(isImageTables({ ...TABLES, builtin: [{ ...TABLES.builtin[0], kind: 'palette' }] })).toBe(false);
    expect(isImageTables({ ...TABLES, builtin: [{ ...TABLES.builtin[0], credit: { source: 'x' } }] })).toBe(false);
    expect(isImageTables({ ...TABLES, builtin: [{ ...TABLES.builtin[0], range: { min: 1 } }] })).toBe(false);
    expect(isImageTables({ ...TABLES, imported: [{ ...IMPORTED, format: 'jpeg' }] })).toBe(false);
    expect(isImageTables({ ...TABLES, imported: [{ ...IMPORTED, entries: 1.5 }] })).toBe(false);
    expect(isImageTables(null)).toBe(false);
    expect(isImportedTables({ items: [{ id: 'x' }] })).toBe(false);
    expect(isImportedTables({})).toBe(false);
  });
});

describe('the requests of the image tables', () => {
  it('lists the tables', async () => {
    const fetchFn = vi.fn<typeof fetch>(() => Promise.resolve(reply(200, TABLES)));
    const client = createApiClient({ fetch: fetchFn });
    await expect(fetchImageTables(client)).resolves.toEqual(TABLES);
    expect(fetchFn.mock.calls[0]?.[0]).toBe('/api/v1/image-tables');
  });

  it('refuses a catalog that is not the contract', async () => {
    const client = createApiClient({ fetch: () => Promise.resolve(reply(200, { builtin: [] })) });
    await expect(fetchImageTables(client)).rejects.toMatchObject({ kind: 'malformed' });
  });

  it('imports with a JSON body and returns the tables made', async () => {
    const fetchFn = vi.fn<typeof fetch>(() => Promise.resolve(reply(201, { items: [IMPORTED] })));
    const client = createApiClient({ fetch: fetchFn });
    const body = { kind: 'gradient', name: 'IR mine', format: 'png-strip', dataBase64: 'AQID', min: 178, max: 333 } as const;
    await expect(importImageTable(client, body)).resolves.toEqual({ items: [IMPORTED] });
    const [path, init] = fetchFn.mock.calls[0] ?? [];
    expect(path).toBe('/api/v1/image-tables');
    expect(init?.method).toBe('POST');
    expect(JSON.parse(typeof init?.body === 'string' ? init.body : '')).toEqual(body);
  });

  it('keeps the field problems of a refused import', async () => {
    const fields = [{ field: 'data', code: 'image.invalid_table', message: 'line 3: not a colour' }];
    const client = createApiClient({
      fetch: () => Promise.resolve(reply(400, { error: { code: 'image.invalid_table', class: 'invalid_input', message: 'm', requestId: 'r', fields } })),
    });
    const error = await importImageTable(client, { kind: 'lut', name: 'x', format: 'text', data: 'a' }).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiClientError);
    expect(error).toMatchObject({ code: 'image.invalid_table', status: 400 });
    expect((error as ApiClientError).fields[0]?.message).toBe('line 3: not a colour');
  });

  it('deletes by identifier, encoded, and reads 204 as nothing', async () => {
    const fetchFn = vi.fn<typeof fetch>(() => Promise.resolve(new Response(null, { status: 204 })));
    const client = createApiClient({ fetch: fetchFn });
    await expect(deleteImageTable(client, 'a/b')).resolves.toBeNull();
    const [path, init] = fetchFn.mock.calls[0] ?? [];
    expect(path).toBe('/api/v1/image-tables/a%2Fb');
    expect(init?.method).toBe('DELETE');
  });
});
