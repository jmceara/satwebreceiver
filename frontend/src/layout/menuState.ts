// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

/** Browser storage key of the collapsed menu (the `swr.` rule of docs/frontend/i18n.md). */
export const MENU_STORAGE_KEY = 'swr.menu';

/** Only `collapsed` collapses; anything else, or no value, means expanded. */
export function parseCollapsed(value: unknown): boolean {
  return value === 'collapsed';
}

export function readCollapsed(): boolean {
  try {
    return parseCollapsed(window.localStorage.getItem(MENU_STORAGE_KEY));
  } catch {
    // Storage blocked: the menu starts expanded.
    return false;
  }
}

function storeCollapsed(collapsed: boolean): void {
  try {
    window.localStorage.setItem(MENU_STORAGE_KEY, collapsed ? 'collapsed' : 'expanded');
  } catch {
    // Storage blocked: the choice lasts for this page only.
  }
}

/** Collapsed state of the menu on desktop, remembered per browser. */
export function useMenuCollapsed(): readonly [boolean, () => void] {
  const [collapsed, setCollapsed] = useState(readCollapsed);
  const toggle = useCallback(() => {
    setCollapsed((current) => {
      storeCollapsed(!current);
      return !current;
    });
  }, []);
  return [collapsed, toggle];
}
