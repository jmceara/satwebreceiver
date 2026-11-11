// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Types of the Web API (`docs/architecture/api-conventions.md`, `docs/modules/swr-api.md`).
 * Field names are the ones of the JSON bodies; a value the backend could not determine is `null`.
 */

/** Exact names of the standard states. */
export type StandardStateName =
  | 'Available'
  | 'Running'
  | 'Stopped'
  | 'Initializing'
  | 'Warning'
  | 'Error'
  | 'Not Implemented'
  | 'Unsupported';

export const STANDARD_STATE_NAMES: readonly StandardStateName[] = [
  'Available',
  'Running',
  'Stopped',
  'Initializing',
  'Warning',
  'Error',
  'Not Implemented',
  'Unsupported',
];

/** Reason attached to a `Warning` or `Error` state. */
export interface StateReason {
  /** Stable machine-readable code, the key of the translated text. */
  code: string;
  /** English text, shown when no translation exists for `code`. */
  message: string;
}

/** A standard state with its reason and the moment it was entered (RFC 3339, UTC). */
export interface StateInfo {
  state: StandardStateName;
  reason: StateReason | null;
  since: string;
}

/** Body of `GET /api/v1/system/info`. */
export interface SystemInfo {
  name: string;
  /** `MAJOR.MINOR.PATCH`, the same value as the version of the interface. */
  version: string;
  build: {
    number: number;
    revision: string;
    kind: 'ci' | 'local';
  };
  state: StateInfo;
  /** RFC 3339, UTC, millisecond precision. */
  startTime: string;
  uptimeSeconds: number;
  os: {
    name: string | null;
    version: string | null;
  };
  architecture: string;
  hardwareModel: string | null;
}

/** Validation problem of one input field. */
export interface FieldProblem {
  field: string;
  code: string;
  message: string;
}

/** Body of every error response. */
export interface ApiErrorBody {
  error: {
    code: string;
    class: string;
    message: string;
    requestId: string;
    fields?: FieldProblem[];
  };
}
