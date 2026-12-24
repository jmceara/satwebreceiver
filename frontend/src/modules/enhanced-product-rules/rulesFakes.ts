// SPDX-License-Identifier: GPL-3.0-or-later

import { vi } from 'vitest';

import type { EnhancedProductsApi, EnhancedProductsState, RuleDefinition, RuleView } from '../../api/enhancedProducts';
import { ApiClientError } from '../../api/errors';
import type { BuiltinTable } from '../../api/imageTables';

/** A rule of the tests: an enhanced channel 13 of GOES-19, on, with what it made. */
export function rule(id: string, change: Partial<RuleView> = {}): RuleView {
  return {
    id,
    name: `Channel ${id}`,
    enabled: true,
    kind: 'enhanced',
    satellites: ['goes-19'],
    regions: ['FD'],
    channels: ['13'],
    products: [],
    recipe: { type: 'chain', steps: [{ id: 'gradient', parameters: { preset: 'goestools-ir' } }] },
    overlay: { borders: true, states: true, grid: false, colour: 'white' },
    legend: false,
    waitMinutes: 5,
    problem: null,
    needs: [],
    status: { done: 4, skipped: 1, failed: 0, givenUp: 0, replaced: 0, lastError: null, lastMade: '2026-11-19T12:00:00Z' },
    ...change,
  };
}

export const FC = rule('fc', {
  name: 'False colour (FC)',
  kind: 'false-colour',
  channels: [],
  recipe: { type: 'composition', example: 'false-colour-fc' },
  needs: ['2', '13'],
});
export const BROKEN = rule('broken', { problem: { field: 'recipe.steps', reason: 'step 1: unknown operation' } });

export function stateOf(change: Partial<EnhancedProductsState> = {}): EnhancedProductsState {
  return {
    enabled: true,
    running: true,
    counters: { waiting: 1, done: 22, skipped: 5, givenUp: 1, failed: 0, dropped: 0 },
    backfill: null,
    rules: [rule('ch13-enhanced'), FC, BROKEN],
    compositions: [
      { id: 'false-colour-fc', title: 'False colour (FC)', note: 'Example', requires: ['2', '13'], credit: 'Table: Harry Dove-Robinson, wx-star.com.' },
    ],
    composites: [{ id: 'fc-ir-cold-tops-blend', title: 'Cold tops over FC', note: 'Visual', requires: ['2', '13'], credit: null }],
    maxRules: 32,
    missingBuiltIn: [],
    animationUpgradable: [],
    maxBackfillDays: 31,
    ...change,
  };
}

export const TABLES: { builtin: readonly BuiltinTable[] } = {
  builtin: [
    {
      id: 'goestools-ir',
      kind: 'gradient',
      title: 'Goestools infrared',
      description: '',
      unit: 'K',
      range: null,
      transparent: false,
      credit: { source: '', author: '', license: '', url: '', note: '' },
    },
  ],
};

export const tables = () => Promise.resolve(TABLES);

/** The enhanced products API with spies; the preview finds no recent image. */
export function services(state: EnhancedProductsState = stateOf()) {
  return {
    getState: vi.fn(() => Promise.resolve(state)),
    setEnabled: vi.fn(() => Promise.resolve(state)),
    saveRule: vi.fn((id: string, definition: RuleDefinition) => Promise.resolve({ ...rule(id), ...definition })),
    removeRule: vi.fn(() => Promise.resolve(null)),
    reset: vi.fn(() => Promise.resolve(state)),
    addMissing: vi.fn((enableAnimation?: boolean) =>
      Promise.resolve({
        added: state.missingBuiltIn,
        animated: enableAnimation === true ? state.animationUpgradable : [],
        state: { ...state, missingBuiltIn: [], animationUpgradable: enableAnimation === true ? [] : state.animationUpgradable },
      }),
    ),
    preview: vi.fn(() =>
      Promise.resolve({
        ok: false as const,
        retryAfterSeconds: null,
        error: new ApiClientError({ kind: 'api', code: 'image.product_not_found', message: 'No product of the last seven days is selected by this rule.', status: 404 }),
      }),
    ),
    countBackfill: vi.fn(() => Promise.resolve({ count: 12, truncated: false })),
    startBackfill: vi.fn(() =>
      Promise.resolve({ rule: 'ch13-enhanced', from: '', to: '', total: 12, processed: 0, made: 0, skipped: 0, failed: 0, running: true, cancelled: false }),
    ),
    cancelBackfill: vi.fn(() => Promise.resolve(null)),
  } satisfies EnhancedProductsApi;
}
