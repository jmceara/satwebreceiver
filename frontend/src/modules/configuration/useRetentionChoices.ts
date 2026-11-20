// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { RetentionApi, RetentionProductType } from '../../api/retention';
import { useRequest } from '../../api/useRequest';
import type { RuleChoice, SatelliteChoice } from './RetentionPolicyForm';

/** What the retention forms offer to choose from (task 257). */
export interface RetentionChoices {
  /** The satellite profiles, by name. */
  readonly satellites: readonly SatelliteChoice[];
  /** The product types in the store and those the plugin can deliver. */
  readonly types: readonly RetentionProductType[];
  /** The rules of the enhanced products. */
  readonly rules: readonly RuleChoice[];
  /** The lists are still loading. */
  readonly loading: boolean;
  /** The satellites or the types could not be loaded (a missing list of rules is not an error: the images may be off). */
  readonly failed: boolean;
}

/** Loads the lists once; they are never typed, so a form without them says so. */
export function useRetentionChoices(api: RetentionApi): RetentionChoices {
  const loadSatellites = useCallback((signal: AbortSignal) => api.getRetentionSatellites({ signal }), [api]);
  const loadTypes = useCallback((signal: AbortSignal) => api.getRetentionProductTypes({ signal }), [api]);
  const loadRules = useCallback((signal: AbortSignal) => api.getRetentionRules({ signal }), [api]);
  const satellites = useRequest(loadSatellites);
  const types = useRequest(loadTypes);
  const rules = useRequest(loadRules);
  return {
    satellites: (satellites.data?.profiles ?? []).map((view) => ({ id: view.profile.id, name: view.profile.name })),
    types: types.data?.items ?? [],
    rules: (rules.data?.rules ?? []).map((rule) => ({ id: rule.id, name: rule.name })),
    loading: satellites.status === 'loading' || types.status === 'loading',
    failed: satellites.status === 'error' || types.status === 'error',
  };
}
