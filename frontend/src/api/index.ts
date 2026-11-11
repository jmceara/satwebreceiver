// SPDX-License-Identifier: GPL-3.0-or-later

import { createApiClient } from './client';

export { API_PREFIX, DEFAULT_TIMEOUT_MS, createApiClient } from './client';
export type { ApiClient, ApiClientOptions, HttpMethod, RequestOptions } from './client';
export { ApiClientError, CLIENT_ERROR_CODES, isApiClientError } from './errors';
export type { ApiErrorKind } from './errors';
export type {
  ApiErrorBody,
  FieldProblem,
  StandardStateName,
  StateInfo,
  StateReason,
  SystemInfo,
} from './types';

/** The client the interface uses: same origin as the page. */
export const api = createApiClient();
