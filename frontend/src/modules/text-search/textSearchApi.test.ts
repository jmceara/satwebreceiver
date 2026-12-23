// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { CATALOG, recordOf, resultOf, savedFilter, bulletinRow } from './textSearchFixtures';
import { attachmentName, createTextSearchApi, isQueryResult, isTextCatalog, isTextRecord } from './textSearchApi';

describe('the guards', () => {
  it('accept the answers of the API and refuse what is not one', () => {
    expect(isTextCatalog(CATALOG)).toBe(true);
    expect(isTextCatalog({ ...CATALOG, limits: { maxDepth: 5 } })).toBe(false);
    expect(isTextCatalog({ sources: [{ key: 'x' }] })).toBe(false);
    expect(isQueryResult(resultOf([bulletinRow(1)]))).toBe(true);
    expect(isQueryResult({ ...resultOf([]), total: 'many' })).toBe(false);
    expect(isTextRecord(recordOf(3))).toBe(true);
    expect(isTextRecord({ source: 'bulletins', id: 3 })).toBe(false);
  });

  it('reads the file name of a download and refuses a path', () => {
    expect(attachmentName('attachment; filename="swr-text-bulletins-20261223T101500Z.csv"', 'x')).toBe('swr-text-bulletins-20261223T101500Z.csv');
    expect(attachmentName(null, 'fallback.csv')).toBe('fallback.csv');
    expect(attachmentName('attachment; filename="../../etc/passwd"', 'fallback.csv')).toBe('fallback.csv');
  });
});

describe('the calls', () => {
  it('post the search as JSON and fill in what the server leaves out', async () => {
    const request = vi.fn((path: string, accept: (body: unknown) => boolean, options?: { method?: string; body?: unknown }) => {
      expect(path).toBe('/api/v1/text-search/query');
      expect(options?.method).toBe('POST');
      const answer = { ...resultOf([bulletinRow(1)]) } as Record<string, unknown>;
      delete answer['sourceRows'];
      const row = { ...(answer['rows'] as Record<string, unknown>[])[0] } as Record<string, unknown>;
      delete row['cut'];
      answer['rows'] = [row];
      expect(accept(answer)).toBe(true);
      return Promise.resolve(answer);
    });
    const api = createTextSearchApi({ request } as never);
    const result = await api.query({ source: 'bulletins', page: 2 });
    expect(result.sourceRows).toBeNull();
    expect(result.rows[0]?.cut).toEqual([]);
    expect(request.mock.calls[0]?.[2]?.body).toEqual({ source: 'bulletins', page: 2 });
  });

  it('read, save and delete the saved filters', async () => {
    const calls: [string, string | undefined][] = [];
    const request = vi.fn((path: string, _accept: unknown, options?: { method?: string }) => {
      calls.push([path, options?.method]);
      if (options?.method === 'DELETE') return Promise.resolve(null);
      if (path.endsWith('/filters') && options?.method === undefined) return Promise.resolve({ filters: [savedFilter(1, 'A')] });
      return Promise.resolve(savedFilter(1, 'A'));
    });
    const api = createTextSearchApi({ request } as never);
    expect((await api.listSaved()).map((f) => f.name)).toEqual(['A']);
    await api.createSaved({ name: 'A', source: 'bulletins' });
    await api.updateSaved(1, { name: 'A', source: 'bulletins' });
    expect(await api.deleteSaved(1)).toBeNull();
    expect(calls).toEqual([
      ['/api/v1/text-search/filters', undefined],
      ['/api/v1/text-search/filters', 'POST'],
      ['/api/v1/text-search/filters/1', 'PUT'],
      ['/api/v1/text-search/filters/1', 'DELETE'],
    ]);
  });

  it('download an export with its name and rows, and turn a refusal into an error of the API', async () => {
    const fetchFn = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        new Response('a,b\n', {
          status: 200,
          headers: {
            'Content-Disposition': 'attachment; filename="swr-text-bulletins-1.csv"',
            'X-Export-Rows': '1',
            'X-Export-Truncated': 'false',
          },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ error: { code: 'textsearch.too_many_exports', class: 'resource_limit_exceeded', message: 'm', requestId: 'r1' } }), {
          status: 429,
        }),
      );
    const api = createTextSearchApi({ request: vi.fn() } as never, fetchFn);
    const done = await api.exportSearch({ source: 'bulletins', format: 'csv' });
    expect([done.fileName, done.rows, done.truncated]).toEqual(['swr-text-bulletins-1.csv', 1, false]);
    expect(await done.blob.text()).toBe('a,b\n');
    expect(JSON.parse(fetchFn.mock.calls[0]?.[1]?.body as string)).toEqual({ source: 'bulletins', format: 'csv' });
    await expect(api.exportSearch({ source: 'bulletins', format: 'csv' })).rejects.toMatchObject({
      code: 'textsearch.too_many_exports',
      status: 429,
    });
    fetchFn.mockRejectedValueOnce(new TypeError('offline'));
    await expect(api.exportSearch({ source: 'bulletins', format: 'csv' })).rejects.toBeInstanceOf(ApiClientError);
  });
});
