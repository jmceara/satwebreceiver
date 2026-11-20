// SPDX-License-Identifier: GPL-3.0-or-later

import { vi } from 'vitest';

import type {
  RetentionApi,
  RetentionPolicy,
  RetentionPreview,
  RetentionProductTypes,
  RetentionRun,
  RetentionStatus,
} from '../../api/retention';

/** Fakes of the retention resources for the tests of the two retention forms (task 257). */
export const SATELLITE_LIST = {
  profiles: [{ profile: { id: 'goes-18', name: 'GOES-18' } }, { profile: { id: 'goes-19', name: 'GOES-19' } }],
} as never;

export const PRODUCT_TYPES: RetentionProductTypes = {
  items: [
    { productType: 'image-abi', group: 'images', count: 120, bytes: 5_000_000, deliverable: true },
    { productType: 'lrit-image', group: 'images', count: 0, bytes: 0, deliverable: true },
    { productType: 'emwin-text', group: 'other', count: 40, bytes: 80_000, deliverable: true },
    { productType: 'unhandled-dcs', group: 'other', count: 3, bytes: 3_000, deliverable: true },
  ],
};

export const STATUS: RetentionStatus = {
  state: 'Stopped',
  reason: null,
  runningPolicy: null,
  nextRun: null,
  intervalMinutes: 60,
  compactionVerifyFailed: 0,
  policies: [],
};

export function previewOf(policyId: string, count: number, totalBytes: number): RetentionPreview {
  return { policyId, digest: `digest-${policyId}`, count, totalBytes, estimate: null, items: [], nextCursor: null };
}

type PolicyChange = { -readonly [K in keyof RetentionPolicy]?: RetentionPolicy[K] | undefined };

/** A policy with the defaults of the Simple choices; an `undefined` in `change` removes the field. */
export function policyOf(id: string, change: PolicyChange = {}): RetentionPolicy {
  const policy: Record<string, unknown> = {
    id,
    name: id,
    enabled: false,
    action: 'delete',
    area: 'products',
    satellites: [],
    productTypes: [],
    statuses: [],
    maxAge: { value: 5, unit: 'minutes' },
    digest: `digest-${id}`,
    ...change,
  };
  return Object.fromEntries(Object.entries(policy).filter(([, value]) => value !== undefined)) as unknown as RetentionPolicy;
}

export function runOf(policyId: string, change: Partial<RetentionRun> = {}): RetentionRun {
  return {
    id: `run-${policyId}-1`,
    policyId,
    policyName: policyId,
    action: 'delete',
    criterion: 'maxAge=5 minutes',
    trigger: 'manual',
    startedAt: '2026-11-20T10:00:00.000Z',
    endedAt: '2026-11-20T10:00:01.000Z',
    outcome: 'completed',
    outcomeDetail: null,
    filesRemoved: 43,
    bytesReleased: 83_000,
    errors: 0,
    filesSkipped: 0,
    ...change,
  };
}

/** A retention API whose calls are spies; `policies` is what the server holds now. */
export function fakeRetention(
  policies: readonly RetentionPolicy[] = [],
  count = 43,
): RetentionApi & { readonly spies: Record<string, ReturnType<typeof vi.fn>> } {
  let held = [...policies];
  const runs: RetentionRun[] = [];
  const spies = {
    save: vi.fn((id: string, draft: Parameters<RetentionApi['saveRetentionPolicy']>[1]) => {
      const policy = policyOf(id, {
        name: draft.name,
        satellites: draft.satellites,
        productTypes: draft.productTypes,
        statuses: draft.statuses,
        ...(draft.criterion === 'maxAge'
          ? { maxAge: { value: draft.limit, unit: draft.unit ?? 'days' } }
          : { maxAge: undefined, [draft.criterion]: draft.limit }),
      });
      held = [...held.filter((item) => item.id !== id), policy];
      return Promise.resolve(policy);
    }),
    preview: vi.fn((id: string) => Promise.resolve(previewOf(id, count, count * 2_000))),
    enable: vi.fn((id: string) => {
      held = held.map((item) => (item.id === id ? { ...item, enabled: true } : item));
      return Promise.resolve(held.find((item) => item.id === id) as RetentionPolicy);
    }),
    disable: vi.fn((id: string) => {
      held = held.map((item) => (item.id === id ? { ...item, enabled: false } : item));
      return Promise.resolve(held.find((item) => item.id === id) as RetentionPolicy);
    }),
    run: vi.fn((id: string) => {
      runs.unshift(runOf(id, { id: `run-${id}-${String(runs.length + 1)}`, filesRemoved: count, bytesReleased: count * 2_000 }));
      return Promise.resolve({ requested: true });
    }),
    remove: vi.fn(() => Promise.resolve(null)),
  };
  return {
    spies,
    getRetention: () => Promise.resolve({ ...STATUS, policies: held }),
    getRetentionRuns: () => Promise.resolve({ items: runs, total: runs.length, nextCursor: null }),
    saveRetentionPolicy: spies.save,
    previewRetentionPolicy: spies.preview,
    enableRetentionPolicy: spies.enable,
    disableRetentionPolicy: spies.disable,
    runRetentionPolicy: spies.run,
    removeRetentionPolicy: spies.remove,
    getRetentionProductTypes: () => Promise.resolve(PRODUCT_TYPES),
    getRetentionSatellites: () => Promise.resolve(SATELLITE_LIST),
    getRetentionRules: () => Promise.resolve({ rules: [] } as never),
  };
}
