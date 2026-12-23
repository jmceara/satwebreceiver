// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from './client';
import { ENHANCED_PRODUCTS_BASE, isEnhancedProductsState, type EnhancedProductsState } from './enhancedProducts';
import { isSatelliteList } from './guards';
import { STANDARD_STATE_NAMES, type SatelliteList, type StandardStateName } from './types';

/** The criterion keys of a retention policy; a policy has exactly one (task 171; the age has a unit since task 257). */
export const CRITERION_KEYS = ['maxAge', 'maxTotalMib', 'maxFiles'] as const;
export type CriterionKey = (typeof CRITERION_KEYS)[number];

/** The units of a maximum age and of a schedule (task 257). */
export const PERIOD_UNITS = ['minutes', 'hours', 'days', 'weeks'] as const;
export type PeriodUnit = (typeof PERIOD_UNITS)[number];

/** Minutes in one unit. */
export const UNIT_MINUTES: Readonly<Record<PeriodUnit, number>> = {
  minutes: 1,
  hours: 60,
  days: 1_440,
  weeks: 10_080,
};

/** Bounds the server enforces, in minutes (`docs/operations/retention.md`). */
export const MIN_AGE_MINUTES = 5;
export const MAX_AGE_MINUTES = 36_500 * 1_440;
export const MIN_SCHEDULE_MINUTES = 5;
export const MAX_SCHEDULE_MINUTES = 52 * 10_080;

/** The statuses a policy can select; a product in progress or of unknown status is never selected. */
export const RETENTION_STATUSES = ['complete', 'incomplete'] as const;
export type RetentionStatusName = (typeof RETENTION_STATUSES)[number];

/** A maximum age. */
export interface Age {
  readonly value: number;
  readonly unit: PeriodUnit;
}

/** How often a policy runs. */
export interface Schedule {
  readonly every: number;
  readonly unit: PeriodUnit;
}

/** What a policy does to the files it selects (tasks 171, 223 and 224). */
export const RETENTION_ACTIONS = ['delete', 'compactLossless', 'reduce'] as const;
export type RetentionAction = (typeof RETENTION_ACTIONS)[number];

/** Whether the action acts on the received images and only by age (compaction and reduction). */
export const actsByAgeOnly = (action: RetentionAction): boolean => action !== 'delete';

/** The divisors of the width and height a reduction accepts (task 224). */
export const REDUCE_DIVISORS = [1, 2, 4] as const;
export type ReduceDivisor = (typeof REDUCE_DIVISORS)[number];
/** The encodings of a reduced file: lossy JPEG, or lossless WebP (with a divisor above 1). */
export const REDUCE_ENCODINGS = ['jpeg', 'webpLossless'] as const;
export type ReduceEncoding = (typeof REDUCE_ENCODINGS)[number];
/** The JPEG quality range of a reduction. */
export const REDUCE_QUALITY_MIN = 60;
export const REDUCE_QUALITY_MAX = 95;
/** The least age of a reduction, in days. */
export const MIN_REDUCE_AGE_DAYS = 7;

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
  /** Satellite profiles; empty: every satellite (task 257). */
  readonly satellites: readonly string[];
  /** Product types; empty: every type (task 257). */
  readonly productTypes: readonly string[];
  /** Reception statuses; empty: any status that is not in progress or unknown (task 257). */
  readonly statuses: readonly RetentionStatusName[];
  /** The derived versions of one rule of automatic enhanced products (task 249); absent: any. */
  readonly rule?: string | undefined;
  readonly maxAge?: Age;
  readonly maxTotalMib?: number;
  readonly maxFiles?: number;
  /** How often it runs; absent: the interval of the configuration. */
  readonly schedule?: Schedule;
  /** Of a `reduce` policy: width and height are divided by this. */
  readonly scaleDivisor?: ReduceDivisor | undefined;
  /** Of a `reduce` policy: the encoding of the reduced file. */
  readonly encoding?: ReduceEncoding | undefined;
  /** Of a `reduce` policy with the `jpeg` encoding: the quality, 60 to 95. */
  readonly quality?: number | undefined;
  readonly digest: string;
}

/** What a save sends: everything but the flag (enabling is its own command). */
export interface RetentionPolicyDraft {
  readonly name: string;
  readonly action: RetentionAction;
  readonly area: RetentionArea;
  readonly satellites: readonly string[];
  readonly productTypes: readonly string[];
  readonly statuses: readonly RetentionStatusName[];
  /** The derived versions of one rule of automatic enhanced products (task 249); `null`: any. */
  readonly rule?: string | null | undefined;
  readonly criterion: CriterionKey;
  /** The number of the criterion: of `unit` for `maxAge`, MiB for `maxTotalMib`, files for `maxFiles`. */
  readonly limit: number;
  /** The unit of a `maxAge`. */
  readonly unit?: PeriodUnit | undefined;
  /** How often it runs; `null`: the interval of the configuration. */
  readonly schedule?: Schedule | null | undefined;
  /** Of a `reduce` policy (task 224). */
  readonly scaleDivisor?: ReduceDivisor | undefined;
  readonly encoding?: ReduceEncoding | undefined;
  readonly quality?: number | undefined;
}

/** A product type the form offers: in the store, delivered by the plugin, or both (task 257). */
export interface RetentionProductType {
  readonly productType: string;
  readonly group: 'images' | 'other';
  /** Files of this type in the store. */
  readonly count: number;
  readonly bytes: number;
  /** Whether the receiving plugin can deliver it. */
  readonly deliverable: boolean;
}

/** `GET /api/v1/storage/retention/product-types`. */
export interface RetentionProductTypes {
  readonly items: readonly RetentionProductType[];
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

const isUnit = (value: unknown): value is PeriodUnit => (PERIOD_UNITS as readonly unknown[]).includes(value);
const isTextList = (value: unknown): value is string[] => Array.isArray(value) && value.every(isText);
const isAge = (value: unknown): value is Age => isObject(value) && isCount(value['value']) && isUnit(value['unit']);
const isSchedule = (value: unknown): value is Schedule =>
  isObject(value) && isCount(value['every']) && isUnit(value['unit']);

export function isRetentionPolicy(value: unknown): value is RetentionPolicy {
  if (!isObject(value)) return false;
  const criteria = CRITERION_KEYS.filter((key) => key in value);
  return (
    isText(value['id']) &&
    isText(value['name']) &&
    typeof value['enabled'] === 'boolean' &&
    (RETENTION_ACTIONS as readonly unknown[]).includes(value['action']) &&
    (RETENTION_AREAS as readonly unknown[]).includes(value['area']) &&
    isTextList(value['satellites']) &&
    isTextList(value['productTypes']) &&
    Array.isArray(value['statuses']) &&
    value['statuses'].every((status) => (RETENTION_STATUSES as readonly unknown[]).includes(status)) &&
    (value['rule'] === undefined || isText(value['rule'])) &&
    criteria.length === 1 &&
    criteria.every((key) => (key === 'maxAge' ? isAge(value[key]) : isCount(value[key]))) &&
    (value['schedule'] === undefined || isSchedule(value['schedule'])) &&
    (value['action'] !== 'reduce' ||
      ((REDUCE_DIVISORS as readonly unknown[]).includes(value['scaleDivisor']) &&
        (REDUCE_ENCODINGS as readonly unknown[]).includes(value['encoding']) &&
        (value['encoding'] !== 'jpeg' || isCount(value['quality'])))) &&
    isText(value['digest'])
  );
}

function isProductType(value: unknown): value is RetentionProductType {
  return (
    isObject(value) &&
    isText(value['productType']) &&
    (value['group'] === 'images' || value['group'] === 'other') &&
    isCount(value['count']) &&
    isCount(value['bytes']) &&
    typeof value['deliverable'] === 'boolean'
  );
}

export function isRetentionProductTypes(value: unknown): value is RetentionProductTypes {
  return isObject(value) && Array.isArray(value['items']) && value['items'].every(isProductType);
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

/** The criterion of a stored policy: its number, and the unit of an age. */
export function criterionOf(policy: RetentionPolicy): {
  readonly key: CriterionKey;
  readonly limit: number;
  readonly unit: PeriodUnit | undefined;
} {
  if (policy.maxAge !== undefined) return { key: 'maxAge', limit: policy.maxAge.value, unit: policy.maxAge.unit };
  if (policy.maxTotalMib !== undefined) return { key: 'maxTotalMib', limit: policy.maxTotalMib, unit: undefined };
  if (policy.maxFiles !== undefined) return { key: 'maxFiles', limit: policy.maxFiles, unit: undefined };
  return { key: 'maxAge', limit: 0, unit: 'days' };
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
  /** The product types a policy can name (task 257). */
  getRetentionProductTypes: (options?: { signal?: AbortSignal }) => Promise<RetentionProductTypes>;
  /** The satellite profiles a policy can name (task 257). */
  getRetentionSatellites: (options?: { signal?: AbortSignal }) => Promise<SatelliteList>;
  /** The rules of the enhanced products, whose derived versions a policy can name (task 249). */
  getRetentionRules: (options?: { signal?: AbortSignal }) => Promise<EnhancedProductsState>;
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
          satellites: draft.satellites,
          productTypes: draft.productTypes,
          statuses: draft.statuses,
          ...(draft.rule !== undefined && draft.rule !== null && { rule: draft.rule }),
          ...(draft.action === 'reduce' && {
            scaleDivisor: draft.scaleDivisor,
            encoding: draft.encoding,
            ...(draft.encoding === 'jpeg' && { quality: draft.quality }),
          }),
          [draft.criterion]:
            draft.criterion === 'maxAge' ? { value: draft.limit, unit: draft.unit ?? 'days' } : draft.limit,
          ...(draft.schedule !== undefined && draft.schedule !== null && { schedule: draft.schedule }),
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
    getRetentionProductTypes: (options) => request(`${BASE}/product-types`, isRetentionProductTypes, options),
    getRetentionSatellites: (options) => request('/api/v1/satellites', isSatelliteList, options),
    getRetentionRules: (options) => request(ENHANCED_PRODUCTS_BASE, isEnhancedProductsState, options),
  };
}
