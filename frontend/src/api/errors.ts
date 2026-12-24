// SPDX-License-Identifier: GPL-3.0-or-later

import type { FieldProblem } from './types';

/**
 * What went wrong with a request.
 *
 * - `api`: the backend answered with an error body (`code`, `class`, `requestId` and, for input
 *   validation, `fields` come from it).
 * - `network`: no answer arrived (backend stopped, connection refused or cut).
 * - `timeout`: no complete answer within the time limit.
 * - `aborted`: the caller cancelled the request.
 * - `malformed`: an answer arrived but is not what the contract says (not JSON, wrong shape, or an
 *   error status without an error body, for example from a proxy).
 */
export type ApiErrorKind = 'api' | 'network' | 'timeout' | 'aborted' | 'malformed';

/** Codes of the errors produced by the client itself. They are never sent by the backend. */
export const CLIENT_ERROR_CODES = {
  network: 'client.network_error',
  timeout: 'client.timeout',
  aborted: 'client.aborted',
  malformed: 'client.malformed_response',
  unexpected: 'client.unexpected_response',
} as const;

export interface ApiClientErrorInit {
  kind: ApiErrorKind;
  code: string;
  message: string;
  /** HTTP status; `null` when no answer arrived. */
  status: number | null;
  errorClass?: string | null;
  requestId?: string | null;
  fields?: readonly FieldProblem[];
  /** Seconds the server asked to wait (`Retry-After`), when it sent them. */
  retryAfterSeconds?: number | null;
  /** The parsed JSON body of the answer, when the backend sent more than the error (a conflict carries the current value). */
  body?: unknown;
  cause?: unknown;
}

/** The only error the client throws. */
export class ApiClientError extends Error {
  readonly kind: ApiErrorKind;
  /** Stable code: the key of the translated message. */
  readonly code: string;
  readonly status: number | null;
  /** Error class of the backend model (`invalid_input`, `conflict`, …), when it sent one. */
  readonly errorClass: string | null;
  /** Identifier to look up in the log, when the backend sent one. */
  readonly requestId: string | null;
  readonly fields: readonly FieldProblem[];
  /** Seconds the server asked to wait before trying again (`Retry-After`), or `null`. */
  readonly retryAfterSeconds: number | null;
  /** The parsed JSON body of an `api` error, for the answers that carry data besides the error; `undefined` otherwise. */
  readonly body: unknown;

  constructor(init: ApiClientErrorInit) {
    super(init.message, init.cause === undefined ? undefined : { cause: init.cause });
    this.name = 'ApiClientError';
    this.kind = init.kind;
    this.code = init.code;
    this.status = init.status;
    this.errorClass = init.errorClass ?? null;
    this.requestId = init.requestId ?? null;
    this.fields = init.fields ?? [];
    this.retryAfterSeconds = init.retryAfterSeconds ?? null;
    this.body = init.body;
  }
}

export function isApiClientError(value: unknown): value is ApiClientError {
  return value instanceof ApiClientError;
}
