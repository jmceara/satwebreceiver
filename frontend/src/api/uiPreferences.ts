// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient, RequestOptions } from './client';

/** The administrator defaults of the interface (`interface.*` of the configuration, ADR-044). */
export interface UiPreferencesDefaults {
  readonly dashboardStyle: string;
  readonly dashboardPreset: string;
  readonly theme: string;
  /** `style` keeps the density of the dashboard style. */
  readonly density: string;
  readonly menuVariant: string;
}

/**
 * `GET /api/v1/preferences/ui`. Signed out, `revision`, `updatedAt` and `preferences` are `null` and
 * only `defaults` matters; signed in without a document, `revision` is 0.
 */
export interface UiPreferencesAnswer {
  readonly revision: number | null;
  readonly updatedAt: string | null;
  readonly preferences: Readonly<Record<string, unknown>> | null;
  readonly defaults: UiPreferencesDefaults;
}

/** `PUT /api/v1/preferences/ui`. */
export interface UiPreferencesSaved {
  readonly revision: number;
  readonly updatedAt: string;
}

/** The answer of a stale write (`409 preferences.stale_revision`): the current document. */
export interface UiPreferencesConflict {
  readonly revision: number;
  readonly preferences: Readonly<Record<string, unknown>> | null;
}

export const STALE_REVISION_CODE = 'preferences.stale_revision';

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isText(value: unknown): value is string {
  return typeof value === 'string';
}

function isDefaults(value: unknown): value is UiPreferencesDefaults {
  return (
    isRecord(value) &&
    isText(value['dashboardStyle']) &&
    isText(value['dashboardPreset']) &&
    isText(value['theme']) &&
    isText(value['density']) &&
    isText(value['menuVariant'])
  );
}

function isRevision(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0;
}

export function isUiPreferencesAnswer(value: unknown): value is UiPreferencesAnswer {
  return (
    isRecord(value) &&
    (value['revision'] === null || isRevision(value['revision'])) &&
    (value['updatedAt'] === null || isText(value['updatedAt'])) &&
    (value['preferences'] === null || isRecord(value['preferences'])) &&
    isDefaults(value['defaults'])
  );
}

export function isUiPreferencesSaved(value: unknown): value is UiPreferencesSaved {
  return isRecord(value) && isRevision(value['revision']) && isText(value['updatedAt']);
}

/** The current document carried by a stale-revision error, or `null` when the body is not one. */
export function conflictOf(body: unknown): UiPreferencesConflict | null {
  if (!isRecord(body) || !isRevision(body['revision'])) return null;
  const preferences = body['preferences'];
  if (preferences !== null && !isRecord(preferences)) return null;
  return { revision: body['revision'], preferences };
}

type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;

/** The slice of the API client the preference service uses; tests pass a simulated one. */
export interface UiPreferencesClient {
  readonly getUiPreferences: (options?: Options) => Promise<UiPreferencesAnswer>;
  readonly saveUiPreferences: (
    document: object,
    revision: number,
    options?: Options,
  ) => Promise<UiPreferencesSaved>;
}

/** The two requests over an API client. */
export function uiPreferencesClient(client: Pick<ApiClient, 'request'>): UiPreferencesClient {
  return {
    getUiPreferences: (options) => client.request('/api/v1/preferences/ui', isUiPreferencesAnswer, options),
    saveUiPreferences: (document, revision, options) =>
      client.request('/api/v1/preferences/ui', isUiPreferencesSaved, {
        ...options,
        method: 'PUT',
        body: document,
        headers: { 'If-Match': `"${String(revision)}"` },
      }),
  };
}
