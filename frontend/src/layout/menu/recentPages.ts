// SPDX-License-Identifier: GPL-3.0-or-later

import { MODULES } from '../../app/modules';
import type { ModuleId } from '../../shared/interfaceMode/registry';

/** Browser storage key of the last pages opened (the `swr.` rule of docs/frontend/i18n.md). */
export const RECENT_STORAGE_KEY = 'swr.recentPages';
const KEPT = 8;

/** The last pages opened in this browser, newest first; an unknown name is dropped. */
export function readRecent(): readonly ModuleId[] {
  try {
    const stored: unknown = JSON.parse(window.localStorage.getItem(RECENT_STORAGE_KEY) ?? '[]');
    if (!Array.isArray(stored)) return [];
    return MODULES.filter((module) => module.inMenu && stored.includes(module.id))
      .map((module) => module.id)
      .sort((a, b) => stored.indexOf(a) - stored.indexOf(b));
  } catch {
    return [];
  }
}

export function withRecent(recent: readonly ModuleId[], id: ModuleId): readonly ModuleId[] {
  return [id, ...recent.filter((entry) => entry !== id)].slice(0, KEPT);
}

export function storeRecent(recent: readonly ModuleId[]): void {
  try {
    window.localStorage.setItem(RECENT_STORAGE_KEY, JSON.stringify(recent));
  } catch {
    // Storage blocked: the list lasts for this page only.
  }
}
