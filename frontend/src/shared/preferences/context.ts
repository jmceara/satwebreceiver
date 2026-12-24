// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext, useSyncExternalStore } from 'react';

import type { PreferencesPatch } from './model';
import type { PreferencesService, PreferencesState } from './service';

/** What the interface gets from the preference service. */
export interface UiPreferences {
  readonly state: PreferencesState;
  /** Changes choices: kept in this browser at once and on the server 2 s after the last change. */
  readonly update: (patch: PreferencesPatch) => void;
  /** Sends what waits now: the end of a layout edit. */
  readonly flush: () => Promise<void>;
  /** The answer to a conflict between two devices. */
  readonly resolveConflict: (keep: 'mine' | 'theirs') => Promise<void>;
}

export const PreferencesContext = createContext<PreferencesService | null>(null);

/** The service, or `null` outside a provider (component tests that render a screen alone). */
export function useOptionalPreferencesService(): PreferencesService | null {
  return useContext(PreferencesContext);
}

function useBound(service: PreferencesService): UiPreferences {
  const state = useSyncExternalStore(service.subscribe, service.getSnapshot, service.getSnapshot);
  return {
    state,
    update: (patch) => {
      service.update(patch);
    },
    flush: () => service.flush(),
    resolveConflict: (keep) => service.resolveConflict(keep),
  };
}

/** The preferences, for components that exist only under a `PreferencesProvider`. */
export function useUiPreferences(): UiPreferences {
  const service = useContext(PreferencesContext);
  if (service === null) throw new Error('useUiPreferences must be used inside a PreferencesProvider');
   
  return useBound(service);
}
