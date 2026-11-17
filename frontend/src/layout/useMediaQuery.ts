// SPDX-License-Identifier: GPL-3.0-or-later

import { useSyncExternalStore } from 'react';

/**
 * Mirrors a CSS media query in script, only where behavior (focus, aria) depends on it. The layout
 * itself is decided by CSS. Without `matchMedia` the query does not match.
 */
export function useMediaQuery(query: string): boolean {
  return useSyncExternalStore(
    (notify) => {
      if (typeof window.matchMedia !== 'function') return () => undefined;
      const list = window.matchMedia(query);
      list.addEventListener('change', notify);
      return () => {
        list.removeEventListener('change', notify);
      };
    },
    () => typeof window.matchMedia === 'function' && window.matchMedia(query).matches,
  );
}

/** Width below which the menu is a drawer; matches the CSS breakpoint. */
export const DRAWER_QUERY = '(max-width: 880px)';

/** Width below which one-column screens use dialogs instead of inline panels (a phone); matches the CSS breakpoint. */
export const PHONE_QUERY = '(max-width: 560px)';
