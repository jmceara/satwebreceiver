// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it, vi } from 'vitest';

import absentValues from '../../../tests/data/api/system-info-absent-values.json';
import invalidInput from '../../../tests/data/api/error-invalid-input.json';
import notFound from '../../../tests/data/api/error-not-found.json';
import originNotAllowed from '../../../tests/data/api/error-origin-not-allowed.json';
import systemInfo from '../../../tests/data/api/system-info.json';
import pkg from '../../package.json' with { type: 'json' };

import { MAX_RATE_LIMIT_WAIT_SECONDS, createApiClient, rateLimitWaitMs } from './client';
import { ApiClientError, CLIENT_ERROR_CODES } from './errors';
import { isApiErrorBody, isSystemInfo } from './guards';

// The samples in tests/data/api/ are verified by the backend tests (crates/swr-api/tests/contract.rs):
// both sides test the same contract.

function reply(status: number, body: unknown, contentType = 'application/json'): Response {
  const text = typeof body === 'string' ? body : JSON.stringify(body);
  return new Response(text, { status, headers: { 'Content-Type': contentType } });
}

function clientAnswering(response: () => Response | Promise<Response>) {
  const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(response()));
  return { client: createApiClient({ fetch: fetchMock }), fetchMock };
}

async function failureOf(promise: Promise<unknown>): Promise<ApiClientError> {
  try {
    await promise;
  } catch (error) {
    expect(error).toBeInstanceOf(ApiClientError);
    return error as ApiClientError;
  }
  throw new Error('the request was expected to fail');
}

afterEach(() => {
  vi.useRealTimers();
});

describe('the shared samples', () => {
  it('are accepted by the response guards', () => {
    expect(isSystemInfo(systemInfo)).toBe(true);
    expect(isSystemInfo(absentValues)).toBe(true);
    for (const sample of [notFound, invalidInput, originNotAllowed]) {
      expect(isApiErrorBody(sample)).toBe(true);
    }
  });

  it('report the version of the interface, from the single version source', () => {
    expect(systemInfo.version).toBe(pkg.version);
    expect(systemInfo.version).toBe(__APP_VERSION__);
  });
});

describe('getSystemInfo', () => {
  it('returns the typed body on success and sends the documented request', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(200, systemInfo));
    const info = await client.getSystemInfo();
    expect(info.name).toBe('SatWebReceiver');
    expect(info.state.state).toBe('Running');
    expect(info.uptimeSeconds).toBe(3725);
    expect(info.hardwareModel).toBe('Raspberry Pi 4 Model B Rev 1.4');

    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/system/info');
    expect(init?.method).toBe('GET');
    expect(init?.headers).toEqual({ Accept: 'application/json' });
    expect(init?.body).toBeUndefined();
    expect(init?.cache).toBe('no-store');
    expect(init?.credentials).toBe('same-origin');
  });

  it('keeps values the backend could not determine as null', async () => {
    const { client } = clientAnswering(() => reply(200, absentValues));
    const info = await client.getSystemInfo();
    expect(info.os).toEqual({ name: null, version: null });
    expect(info.hardwareModel).toBeNull();
    expect(info.state.state).toBe('Warning');
    // The reason is whatever the shared sample carries; its translation is checked with the catalog.
    expect(info.state.reason?.code).toBe(absentValues.state.reason.code);
  });

  it('ignores fields added by a newer backend', async () => {
    const { client } = clientAnswering(() => reply(200, { ...systemInfo, futureField: [1, 2] }));
    await expect(client.getSystemInfo()).resolves.toMatchObject({ name: 'SatWebReceiver' });
  });

  it('uses the base URL when one is given', async () => {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(200, systemInfo)));
    const client = createApiClient({ baseUrl: 'http://127.0.0.1:8787', fetch: fetchMock });
    await client.getSystemInfo();
    expect(fetchMock.mock.calls[0]?.[0]).toBe('http://127.0.0.1:8787/api/v1/system/info');
  });
});

describe('an API error', () => {
  it('becomes a typed error with the code, message, status and request identifier', async () => {
    const { client } = clientAnswering(() => reply(404, notFound));
    const error = await failureOf(client.getSystemInfo());
    expect(error.kind).toBe('api');
    expect(error.code).toBe('api.not_found');
    expect(error.message).toBe('There is no API resource at this path.');
    expect(error.status).toBe(404);
    expect(error.errorClass).toBe('not_found');
    expect(error.requestId).toBe(notFound.error.requestId);
    expect(error.fields).toEqual([]);
  });

  it('carries the field problems of an input validation error', async () => {
    const { client } = clientAnswering(() => reply(400, invalidInput));
    const error = await failureOf(client.getSystemInfo());
    expect(error.status).toBe(400);
    expect(error.code).toBe('config.invalid_value');
    expect(error.fields).toEqual([
      {
        field: 'sampleRateSps',
        code: 'config.out_of_range',
        message: 'The value must be between 225001 and 3200000.',
      },
    ]);
  });

  it('is told apart from an error status that has no error body', async () => {
    const { client } = clientAnswering(() => reply(502, '<html>Bad gateway</html>', 'text/html'));
    const error = await failureOf(client.getSystemInfo());
    expect(error.kind).toBe('malformed');
    expect(error.code).toBe(CLIENT_ERROR_CODES.unexpected);
    expect(error.status).toBe(502);
    expect(error.requestId).toBeNull();
  });
});

describe('a request that does not complete', () => {
  it('reports a network failure when no answer arrives', async () => {
    const cause = new TypeError('Failed to fetch');
    const fetchMock = vi.fn<typeof fetch>(() => Promise.reject(cause));
    const client = createApiClient({ fetch: fetchMock });
    const error = await failureOf(client.getSystemInfo());
    expect(error.kind).toBe('network');
    expect(error.code).toBe(CLIENT_ERROR_CODES.network);
    expect(error.status).toBeNull();
    expect(error.cause).toBe(cause);
  });

  it('reports a timeout and aborts the underlying request', async () => {
    vi.useFakeTimers();
    let seen: AbortSignal | null | undefined;
    const fetchMock = vi.fn<typeof fetch>(
      (_url, init) =>
        new Promise<Response>((_resolve, reject) => {
          seen = init?.signal;
          init?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        }),
    );
    const client = createApiClient({ fetch: fetchMock, timeoutMs: 5000 });
    const outcome = failureOf(client.getSystemInfo());
    await vi.advanceTimersByTimeAsync(4999);
    expect(seen?.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    const error = await outcome;
    expect(error.kind).toBe('timeout');
    expect(error.code).toBe(CLIENT_ERROR_CODES.timeout);
    expect(seen?.aborted).toBe(true);
  });

  it('lets a request override the time limit', async () => {
    vi.useFakeTimers();
    const fetchMock = vi.fn<typeof fetch>(
      (_url, init) =>
        new Promise<Response>((_resolve, reject) => {
          init?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        }),
    );
    const client = createApiClient({ fetch: fetchMock, timeoutMs: 60_000 });
    const outcome = failureOf(client.getSystemInfo({ timeoutMs: 100 }));
    await vi.advanceTimersByTimeAsync(100);
    expect((await outcome).kind).toBe('timeout');
  });

  it('reports cancellation by the caller, not a timeout', async () => {
    const fetchMock = vi.fn<typeof fetch>(
      (_url, init) =>
        new Promise<Response>((_resolve, reject) => {
          init?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        }),
    );
    const client = createApiClient({ fetch: fetchMock });
    const controller = new AbortController();
    const outcome = failureOf(client.getSystemInfo({ signal: controller.signal }));
    controller.abort();
    const error = await outcome;
    expect(error.kind).toBe('aborted');
    expect(error.code).toBe(CLIENT_ERROR_CODES.aborted);
  });

  it('does not send a request that was cancelled before it started', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(200, systemInfo));
    const controller = new AbortController();
    controller.abort();
    fetchMock.mockImplementation((_url, init) =>
      init?.signal?.aborted === true
        ? Promise.reject(new DOMException('aborted', 'AbortError'))
        : Promise.resolve(reply(200, systemInfo)),
    );
    const error = await failureOf(client.getSystemInfo({ signal: controller.signal }));
    expect(error.kind).toBe('aborted');
  });
});

describe('a malformed answer', () => {
  it.each([
    ['text that is not JSON', 'not json'],
    ['an empty body', ''],
    ['an array', '[1,2,3]'],
    ['a JSON null', 'null'],
  ])('is rejected: %s', async (_name, body) => {
    const { client } = clientAnswering(() => reply(200, body));
    const error = await failureOf(client.getSystemInfo());
    expect(error.kind).toBe('malformed');
    expect(error.code).toBe(CLIENT_ERROR_CODES.malformed);
    expect(error.status).toBe(200);
  });

  it('is rejected when a required field is missing or has the wrong type', async () => {
    const withoutVersion: Record<string, unknown> = { ...systemInfo };
    delete withoutVersion['version'];
    const mutations: unknown[] = [
      withoutVersion,
      { ...systemInfo, uptimeSeconds: '3725' },
      { ...systemInfo, uptimeSeconds: -1 },
      { ...systemInfo, state: { ...systemInfo.state, state: 'Sleeping' } },
      { ...systemInfo, state: { ...systemInfo.state, reason: 'text' } },
      { ...systemInfo, os: { name: 5, version: null } },
      { ...systemInfo, hardwareModel: undefined },
      { ...systemInfo, build: { ...systemInfo.build, kind: 'unknown' } },
    ];
    for (const body of mutations) {
      const { client } = clientAnswering(() => reply(200, body));
      const error = await failureOf(client.getSystemInfo());
      expect(error.code).toBe(CLIENT_ERROR_CODES.malformed);
    }
  });

  it('is rejected when the text of the body cannot be read', async () => {
    const broken = new Response(
      new ReadableStream({
        start(controller) {
          controller.error(new TypeError('connection reset'));
        },
      }),
      { status: 200 },
    );
    const { client } = clientAnswering(() => broken);
    const error = await failureOf(client.getSystemInfo());
    expect(error.kind).toBe('network');
  });
});

describe('request', () => {
  it('sends a JSON body with its content type', async () => {
    const accept = (value: unknown): value is { ok: boolean } =>
      typeof value === 'object' && value !== null && 'ok' in value;
    const { client, fetchMock } = clientAnswering(() => reply(200, { ok: true }));
    const answer = await client.request('/api/v1/example', accept, {
      method: 'POST',
      body: { value: 1 },
    });
    expect(answer.ok).toBe(true);
    const init = fetchMock.mock.calls[0]?.[1];
    expect(init?.method).toBe('POST');
    expect(init?.body).toBe('{"value":1}');
    expect(init?.headers).toEqual({
      Accept: 'application/json',
      'Content-Type': 'application/json',
    });
  });

  it('refuses a path outside the API prefix', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(200, {}));
    const accept = (value: unknown): value is object => typeof value === 'object';
    await expect(client.request('/other/path', accept)).rejects.toThrow(TypeError);
    await expect(client.request('/api/v2/thing', accept)).rejects.toThrow(TypeError);
    expect(fetchMock).not.toHaveBeenCalled();
  });
});

describe('a request refused by the rate limit (task 121)', () => {
  const limited = (retryAfter: string | null = '3') =>
    new Response(
      JSON.stringify({
        error: {
          code: 'api.rate_limited',
          class: 'resource_limit_exceeded',
          message: 'Too many requests; wait a moment before trying again.',
          requestId: 'req-429',
        },
      }),
      {
        status: 429,
        headers: { 'Content-Type': 'application/json', ...(retryAfter === null ? {} : { 'Retry-After': retryAfter }) },
      },
    );

  function limitedClient(responses: (() => Response)[]) {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve((responses.shift() ?? (() => reply(200, systemInfo)))()));
    const sleep = vi.fn<(ms: number, signal?: AbortSignal) => Promise<void>>(() => Promise.resolve());
    const onRateLimited = vi.fn<(seconds: number) => void>();
    const client = createApiClient({ fetch: fetchMock, sleep, onRateLimited });
    return { client, fetchMock, sleep, onRateLimited };
  }

  it('reports the wait and tries a read once more after it', async () => {
    const { client, fetchMock, sleep, onRateLimited } = limitedClient([() => limited('3')]);
    await expect(client.getSystemInfo()).resolves.toEqual(systemInfo);
    expect(onRateLimited).toHaveBeenCalledWith(3);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(sleep).toHaveBeenCalledTimes(1);
    const waited = sleep.mock.calls[0]?.[0] ?? 0;
    expect(waited).toBeGreaterThanOrEqual(3000);
    expect(waited).toBeLessThan(4000);
  });

  it('never retries a read more than once', async () => {
    const { client, fetchMock, sleep, onRateLimited } = limitedClient([() => limited('1'), () => limited('1'), () => limited('1')]);
    const error = await failureOf(client.getSystemInfo());
    expect(error.status).toBe(429);
    expect(error.code).toBe('api.rate_limited');
    expect(error.retryAfterSeconds).toBe(1);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(sleep).toHaveBeenCalledTimes(1);
    expect(onRateLimited).toHaveBeenCalledTimes(1);
  });

  it('does not retry a request that changes something', async () => {
    const { client, fetchMock, sleep, onRateLimited } = limitedClient([() => limited('5')]);
    const error = await failureOf(client.signOut());
    expect(error.code).toBe('api.rate_limited');
    expect(error.retryAfterSeconds).toBe(5);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(sleep).not.toHaveBeenCalled();
    expect(onRateLimited).toHaveBeenCalledWith(5);
  });

  it('does not retry another 429 or a cancelled read', async () => {
    const busy = () =>
      reply(429, { error: { code: 'image.export_busy', class: 'resource_limit_exceeded', message: 'Busy.', requestId: 'r' } });
    const first = limitedClient([busy]);
    await failureOf(first.client.getSystemInfo());
    expect(first.fetchMock).toHaveBeenCalledTimes(1);
    expect(first.onRateLimited).not.toHaveBeenCalled();

    const controller = new AbortController();
    const second = limitedClient([() => limited('2')]);
    second.sleep.mockImplementation(() => {
      controller.abort();
      return Promise.resolve();
    });
    const error = await failureOf(second.client.getSystemInfo({ signal: controller.signal }));
    expect(error.code).toBe('api.rate_limited');
    expect(second.fetchMock).toHaveBeenCalledTimes(1);
  });

  it('waits the server time spread by up to one second, within bounds', () => {
    expect(rateLimitWaitMs(3, () => 0)).toBe(3000);
    expect(rateLimitWaitMs(3, () => 0.999)).toBe(3999);
    expect(rateLimitWaitMs(null, () => 0)).toBe(1000);
    expect(rateLimitWaitMs(0, () => 0)).toBe(1000);
    expect(rateLimitWaitMs(100_000, () => 0)).toBe(MAX_RATE_LIMIT_WAIT_SECONDS * 1000);
  });

  it('reads no wait from a missing or malformed header', async () => {
    const { client } = limitedClient([() => limited(null), () => limited('soon')]);
    const error = await failureOf(client.getSystemInfo());
    expect(error.retryAfterSeconds).toBeNull();
  });
});
