// SPDX-License-Identifier: GPL-3.0-or-later

import { ApiClientError, CLIENT_ERROR_CODES } from './errors';
import { isApiErrorBody, isMonitorHistory, isMonitorSnapshot, isSystemInfo } from './guards';
import type { MonitorHistory, MonitorSnapshot, SystemInfo } from './types';

/** Every API path starts with this prefix (`docs/architecture/api-conventions.md#paths-and-versioning`). */
export const API_PREFIX = '/api/v1';

/** Longest wait for a complete answer, in milliseconds. */
export const DEFAULT_TIMEOUT_MS = 15_000;

export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

export interface RequestOptions {
  /** Default `GET`. */
  method?: HttpMethod;
  /** Sent as JSON (`application/json`). */
  body?: unknown;
  /** Cancels the request; the client then throws an `aborted` error. */
  signal?: AbortSignal;
  /** Overrides the default time limit. */
  timeoutMs?: number;
}

export interface ApiClientOptions {
  /** Origin of the backend; empty (the default) means the origin of the page. */
  baseUrl?: string;
  /** Time limit of every request, unless the request overrides it. */
  timeoutMs?: number;
  /** The `fetch` function; the browser's by default. */
  fetch?: typeof fetch;
}

/** A client of the Web API. All requests of the interface go through one. */
export interface ApiClient {
  /**
   * Sends a request and returns the parsed JSON body, typed by the caller.
   * `accept` checks the shape; a body that fails it is a `malformed` error.
   * @throws ApiClientError for every failure.
   */
  request: <T>(
    path: string,
    accept: (body: unknown) => body is T,
    options?: RequestOptions,
  ) => Promise<T>;
  /** `GET /api/v1/system/info`. */
  getSystemInfo: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SystemInfo>;
  /** `GET /api/v1/monitor/snapshot`. */
  getMonitorSnapshot: (
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<MonitorSnapshot>;
  /** `GET /api/v1/monitor/history/{name}`. */
  getMonitorHistory: (
    name: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<MonitorHistory>;
}

export function createApiClient(options: ApiClientOptions = {}): ApiClient {
  const baseUrl = options.baseUrl ?? '';
  const defaultTimeout = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;

  async function request<T>(
    path: string,
    accept: (body: unknown) => body is T,
    requestOptions: RequestOptions = {},
  ): Promise<T> {
    if (!path.startsWith(`${API_PREFIX}/`)) {
      throw new TypeError(`API paths start with ${API_PREFIX}/`);
    }
    const { method = 'GET', body, signal, timeoutMs = defaultTimeout } = requestOptions;
    const controller = new AbortController();
    let timedOut = false;
    const timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeoutMs);
    const cancel = () => {
      controller.abort();
    };
    if (signal?.aborted === true) {
      cancel();
    } else {
      signal?.addEventListener('abort', cancel, { once: true });
    }

    try {
      const headers: Record<string, string> = { Accept: 'application/json' };
      const init: RequestInit = {
        method,
        headers,
        cache: 'no-store',
        credentials: 'same-origin',
        signal: controller.signal,
      };
      if (body !== undefined) {
        headers['Content-Type'] = 'application/json';
        init.body = JSON.stringify(body);
      }
      const fetchFn = options.fetch ?? fetch;
      let response: Response;
      let text: string;
      try {
        response = await fetchFn(`${baseUrl}${path}`, init);
        text = await response.text();
      } catch (cause) {
        throw interrupted(cause, timedOut, signal);
      }
      return interpret(response, text, accept);
    } finally {
      clearTimeout(timer);
      signal?.removeEventListener('abort', cancel);
    }
  }

  return {
    request,
    getSystemInfo: (requestOptions) => request('/api/v1/system/info', isSystemInfo, requestOptions),
    getMonitorSnapshot: (requestOptions) =>
      request('/api/v1/monitor/snapshot', isMonitorSnapshot, requestOptions),
    getMonitorHistory: (name, requestOptions) =>
      request(
        `/api/v1/monitor/history/${encodeURIComponent(name)}`,
        isMonitorHistory,
        requestOptions,
      ),
  };
}

/** The error for a request that did not complete: timeout, cancellation or network failure. */
function interrupted(cause: unknown, timedOut: boolean, signal?: AbortSignal): ApiClientError {
  if (timedOut) {
    return new ApiClientError({
      kind: 'timeout',
      code: CLIENT_ERROR_CODES.timeout,
      message: 'The server did not answer in time.',
      status: null,
      cause,
    });
  }
  if (signal?.aborted === true) {
    return new ApiClientError({
      kind: 'aborted',
      code: CLIENT_ERROR_CODES.aborted,
      message: 'The request was cancelled.',
      status: null,
      cause,
    });
  }
  return new ApiClientError({
    kind: 'network',
    code: CLIENT_ERROR_CODES.network,
    message: 'The server could not be reached.',
    status: null,
    cause,
  });
}

function parse(text: string): { ok: true; value: unknown } | { ok: false } {
  try {
    return { ok: true, value: JSON.parse(text) as unknown };
  } catch {
    return { ok: false };
  }
}

function interpret<T>(
  response: Response,
  text: string,
  accept: (body: unknown) => body is T,
): T {
  const parsed = parse(text);
  if (!response.ok) {
    if (parsed.ok && isApiErrorBody(parsed.value)) {
      const { error } = parsed.value;
      throw new ApiClientError({
        kind: 'api',
        code: error.code,
        message: error.message,
        status: response.status,
        errorClass: error.class,
        requestId: error.requestId,
        fields: error.fields ?? [],
      });
    }
    // An error status with no error body: not from the backend (a proxy, a stopped backend behind
    // the development server).
    throw new ApiClientError({
      kind: 'malformed',
      code: CLIENT_ERROR_CODES.unexpected,
      message: 'The server answered with an unexpected error.',
      status: response.status,
    });
  }
  if (parsed.ok && accept(parsed.value)) {
    return parsed.value;
  }
  throw new ApiClientError({
    kind: 'malformed',
    code: CLIENT_ERROR_CODES.malformed,
    message: 'The server answered with data the interface does not understand.',
    status: response.status,
  });
}
