// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from './client';
import { STANDARD_STATE_NAMES, type StandardStateName } from './types';

/** The criterion keys of a retention policy; a policy has exactly one (task 171). */
export const CRITERION_KEYS = ['maxAgeDays', 'maxTotalMib', 'maxFiles'] as const;
export type CriterionKey = (typeof CRITERION_KEYS)[number];

/** What a policy does to the files it selects (tasks 171 and 223). */
export const RETENTION_ACTIONS = ['delete', 'compactLossless'] as const;
export type RetentionAction = (typeof RETENTION_ACTIONS)[number];

/** The areas a policy applies to. */
export const RETENTION_AREAS = ['products', 'derived', 'all'] as const;
export type RetentionArea = (typeof RETENTION_AREAS)[number];

/** A policy as the server stores it, with its identifier and the digest of what it selects. */
export interface RetentionPolicy {
  readonly id: string;
  readonly name: string;
  readonly enabled: boolean;
  readonly action: RetentionAction;
  readonly area: RetentionArea;
  readonly satellite: string | null;
  readonly productType: string | null;
  /** The derived versions of one rule of automatic enhanced products (task 249); absent: any. */
  readonly rule?: string | undefined;
  readonly maxAgeDays?: number;
  readonly maxTotalMib?: number;
  readonly maxFiles?: number;
  readonly digest: string;
}

/** What a save sends: everything but the flag (enabling is its own command). */
export interface RetentionPolicyDraft {
  readonly name: string;
  readonly action: RetentionAction;
  readonly area: RetentionArea;
  readonly satellite: string | null;
  readonly productType: string | null;
  /** The derived versions of one rule of automatic enhanced products (task 249); `null`: any. */
  readonly rule?: string | null | undefined;
  readonly criterion: CriterionKey;
  readonly limit: number;
}

/** `GET /api/v1/storage/retention`. */
export interface RetentionStatus {
  readonly state: StandardStateName;
  readonly reason: { readonly code: string; readonly message: string } | null;
  readonly runningPolicy: string | null;
  readonly nextRun: string | null;
  readonly intervalMinutes: number;
  /** New files that did not decode to the pixels of their original since the start. */
  readonly compactionVerifyFailed: number;
  readonly policies: readonly RetentionPolicy[];
}

/** One file a policy selects. `sizeOnDiskBytes` is `null` when the file is missing on disk. */
export interface RetentionCandidate {
  readonly id: string;
  readonly area: string;
  readonly path: string;
  readonly sizeBytes: number;
  readonly sizeOnDiskBytes: number | null;
  readonly productTime: string;
  readonly satellite: string | null;
  readonly productType: string;
  readonly dependants: number;
}

/**
 * What encoding a few of the files of a compaction in memory says about the saving of all of them
 * (nothing is written): shown as "estimate from N samples".
 */
export interface RetentionEstimate {
  readonly samples: number;
  readonly sampleBytesBefore: number;
  readonly sampleBytesAfter: number;
  readonly savingBytes: number;
}

/** `GET /api/v1/storage/retention/policies/{id}/preview`. */
export interface RetentionPreview {
  readonly policyId: string;
  readonly digest: string;
  readonly count: number;
  readonly totalBytes: number;
  /** `null` for a policy that is not a compaction, or when no file could be encoded. */
  readonly estimate: RetentionEstimate | null;
  readonly items: readonly RetentionCandidate[];
  readonly nextCursor: string | null;
}

/** One run of the history. */
export interface RetentionRun {
  readonly id: string;
  readonly policyId: string;
  readonly policyName: string;
  readonly action: string;
  readonly criterion: string;
  readonly trigger: string;
  readonly startedAt: string;
  readonly endedAt: string | null;
  readonly outcome: 'completed' | 'stopped' | 'error' | 'interrupted' | null;
  readonly outcomeDetail: string | null;
  /** Files removed, or compacted by a compaction. */
  readonly filesRemoved: number;
  /** Octets released: removed, or saved by a compaction. */
  readonly bytesReleased: number;
  readonly errors: number;
  /** Files a compaction left as received. */
  readonly filesSkipped: number;
}

/** `GET /api/v1/storage/retention/runs`. */
export interface RetentionRuns {
  readonly items: readonly RetentionRun[];
  readonly total: number;
  readonly nextCursor: string | null;
}

type Json = Record<string, unknown>;

const isObject = (value: unknown): value is Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
const isText = (value: unknown): value is string => typeof value === 'string';
const isTextOrNull = (value: unknown): value is string | null => value === null || isText(value);
const isCount = (value: unknown): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const isCountOrNull = (value: unknown): value is number | null => value === null || isCount(value);

export function isRetentionPolicy(value: unknown): value is RetentionPolicy {
  if (!isObject(value)) return false;
  const criteria = CRITERION_KEYS.filter((key) => key in value);
  return (
    isText(value['id']) &&
    isText(value['name']) &&
    typeof value['enabled'] === 'boolean' &&
    (RETENTION_ACTIONS as readonly unknown[]).includes(value['action']) &&
    (RETENTION_AREAS as readonly unknown[]).includes(value['area']) &&
    isTextOrNull(value['satellite']) &&
    isTextOrNull(value['productType']) &&
    (value['rule'] === undefined || isText(value['rule'])) &&
    criteria.length === 1 &&
    criteria.every((key) => isCount(value[key])) &&
    isText(value['digest'])
  );
}

export function isRetentionStatus(value: unknown): value is RetentionStatus {
  return (
    isObject(value) &&
    (STANDARD_STATE_NAMES as readonly unknown[]).includes(value['state']) &&
    (value['reason'] === null ||
      (isObject(value['reason']) && isText(value['reason']['code']) && isText(value['reason']['message']))) &&
    isTextOrNull(value['runningPolicy']) &&
    isTextOrNull(value['nextRun']) &&
    isCount(value['intervalMinutes']) &&
    isCount(value['compactionVerifyFailed']) &&
    Array.isArray(value['policies']) &&
    value['policies'].every(isRetentionPolicy)
  );
}

function isCandidate(value: unknown): value is RetentionCandidate {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['area']) &&
    isText(value['path']) &&
    isCount(value['sizeBytes']) &&
    isCountOrNull(value['sizeOnDiskBytes']) &&
    isText(value['productTime']) &&
    isTextOrNull(value['satellite']) &&
    isText(value['productType']) &&
    isCount(value['dependants'])
  );
}

function isEstimate(value: unknown): value is RetentionEstimate {
  return (
    isObject(value) &&
    isCount(value['samples']) &&
    isCount(value['sampleBytesBefore']) &&
    isCount(value['sampleBytesAfter']) &&
    isCount(value['savingBytes'])
  );
}

export function isRetentionPreview(value: unknown): value is RetentionPreview {
  return (
    isObject(value) &&
    isText(value['policyId']) &&
    isText(value['digest']) &&
    isCount(value['count']) &&
    isCount(value['totalBytes']) &&
    (value['estimate'] === null || isEstimate(value['estimate'])) &&
    Array.isArray(value['items']) &&
    value['items'].every(isCandidate) &&
    isTextOrNull(value['nextCursor'])
  );
}

const OUTCOMES: readonly unknown[] = ['completed', 'stopped', 'error', 'interrupted', null];

function isRun(value: unknown): value is RetentionRun {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['policyId']) &&
    isText(value['policyName']) &&
    isText(value['action']) &&
    isText(value['criterion']) &&
    isText(value['trigger']) &&
    isText(value['startedAt']) &&
    isTextOrNull(value['endedAt']) &&
    OUTCOMES.includes(value['outcome']) &&
    isTextOrNull(value['outcomeDetail']) &&
    isCount(value['filesRemoved']) &&
    isCount(value['bytesReleased']) &&
    isCount(value['errors']) &&
    isCount(value['filesSkipped'])
  );
}

export function isRetentionRuns(value: unknown): value is RetentionRuns {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isRun) &&
    isCount(value['total']) &&
    isTextOrNull(value['nextCursor'])
  );
}

const isAccepted = (value: unknown): value is { requested: boolean } =>
  isObject(value) && value['requested'] === true;
const isNothing = (value: unknown): value is null => value === null;

/** The criterion of a stored policy. */
export function criterionOf(policy: RetentionPolicy): { readonly key: CriterionKey; readonly limit: number } {
  for (const key of CRITERION_KEYS) {
    const limit = policy[key];
    if (limit !== undefined) return { key, limit };
  }
  return { key: 'maxAgeDays', limit: 0 };
}

/** The retention resources the interface uses. */
export interface RetentionApi {
  getRetention: (options?: { signal?: AbortSignal }) => Promise<RetentionStatus>;
  saveRetentionPolicy: (id: string, draft: RetentionPolicyDraft) => Promise<RetentionPolicy>;
  removeRetentionPolicy: (id: string) => Promise<null>;
  previewRetentionPolicy: (id: string, limit: number) => Promise<RetentionPreview>;
  enableRetentionPolicy: (id: string, digest: string) => Promise<RetentionPolicy>;
  disableRetentionPolicy: (id: string) => Promise<RetentionPolicy>;
  runRetentionPolicy: (id: string, digest: string) => Promise<{ requested: boolean }>;
  getRetentionRuns: (limit: number, offset: number, options?: { signal?: AbortSignal }) => Promise<RetentionRuns>;
}

const BASE = '/api/v1/storage/retention';
const policyPath = (id: string) => `${BASE}/policies/${encodeURIComponent(id)}`;

/** The retention resources over a client (`docs/modules/swr-api.md#retention`). */
export function retentionApi(client: Pick<ApiClient, 'request'>): RetentionApi {
  const { request } = client;
  return {
    getRetention: (options) => request(BASE, isRetentionStatus, options),
    saveRetentionPolicy: (id, draft) =>
      request(policyPath(id), isRetentionPolicy, {
        method: 'PUT',
        body: {
          name: draft.name,
          action: draft.action,
          area: draft.area,
          satellite: draft.satellite,
          productType: draft.productType,
          ...(draft.rule !== undefined && draft.rule !== null && { rule: draft.rule }),
          [draft.criterion]: draft.limit,
        },
      }),
    removeRetentionPolicy: (id) => request(policyPath(id), isNothing, { method: 'DELETE' }),
    previewRetentionPolicy: (id, limit) =>
      request(`${policyPath(id)}/preview?limit=${String(limit)}`, isRetentionPreview),
    enableRetentionPolicy: (id, digest) =>
      request(`${policyPath(id)}/enable`, isRetentionPolicy, { method: 'POST', body: { digest } }),
    disableRetentionPolicy: (id) =>
      request(`${policyPath(id)}/disable`, isRetentionPolicy, { method: 'POST', body: {} }),
    runRetentionPolicy: (id, digest) =>
      request(`${policyPath(id)}/run`, isAccepted, { method: 'POST', body: { digest } }),
    getRetentionRuns: (limit, offset, options) =>
      request(`${BASE}/runs?limit=${String(limit)}&cursor=${String(offset)}`, isRetentionRuns, options),
  };
}
