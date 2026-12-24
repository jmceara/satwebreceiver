// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useMemo, useState, useSyncExternalStore } from 'react';

import {
  BUILT_IN_DEFAULTS,
  useOptionalPreferencesService,
  type DashboardPreset,
  type DashboardStyle,
  type PreferencesStatus,
} from '../preferences';
import { sanitizeDashboard } from './layout';
import type { DashboardLayout } from './types';

/** What the engine needs from the per-user preferences (task 407): the stored layout of a style, and the way to save it. */
export interface DashboardStore {
  /** The stored layout of the style, reduced to what is valid; `undefined` when the person never edited it. */
  readonly stored: DashboardLayout | undefined;
  readonly stationPreset: DashboardPreset;
  /** The density the person chose; `null`: the density of the style. */
  readonly density: 'comfortable' | 'compact' | null;
  /** Saves the layout of the style (`undefined`: back to the default) and sends it now. */
  readonly save: (layout: DashboardLayout | undefined) => Promise<void>;
  readonly status: PreferencesStatus;
  readonly conflict: boolean;
  readonly resolveConflict: (keep: 'mine' | 'theirs') => Promise<void>;
}

const NOTHING = (): (() => void) => () => undefined;

/**
 * The stored layout of `style` from the preference service. Without a provider (a screen rendered alone) the layout
 * lives in this component only and its status is `local`.
 */
export function useDashboardStore(style: DashboardStyle): DashboardStore {
  const service = useOptionalPreferencesService();
  const state = useSyncExternalStore(
    service?.subscribe ?? NOTHING,
    service?.getSnapshot ?? (() => null),
    service?.getSnapshot ?? (() => null),
  );
  const [own, setOwn] = useState<DashboardLayout | undefined>(undefined);
  const raw = state?.document?.dashboards?.[style];
  const stored = useMemo(() => sanitizeDashboard(raw), [raw]);

  const save = useCallback(
    async (layout: DashboardLayout | undefined) => {
      if (service === null) {
        setOwn(layout);
        return;
      }
      service.update({ dashboards: { [style]: layout } });
      await service.flush();
    },
    [service, style],
  );
  const resolveConflict = useCallback(
    async (keep: 'mine' | 'theirs') => {
      await service?.resolveConflict(keep);
    },
    [service],
  );

  if (service === null || state === null) {
    return {
      stored: own,
      stationPreset: BUILT_IN_DEFAULTS.dashboardPreset as DashboardPreset,
      density: null,
      save,
      status: 'local',
      conflict: false,
      resolveConflict,
    };
  }
  return {
    stored,
    stationPreset: state.effective.dashboardPreset,
    density: state.effective.density,
    save,
    status: state.status,
    conflict: state.conflict !== null,
    resolveConflict,
  };
}

/** The dashboard style in use: the person's choice, else the station default; `widgets-story` without a provider. */
export function useEffectiveDashboardStyle(): DashboardStyle {
  const service = useOptionalPreferencesService();
  const state = useSyncExternalStore(
    service?.subscribe ?? NOTHING,
    service?.getSnapshot ?? (() => null),
    service?.getSnapshot ?? (() => null),
  );
  return state?.effective.dashboardStyle ?? 'widgets-story';
}
