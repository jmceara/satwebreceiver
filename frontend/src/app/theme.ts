// SPDX-License-Identifier: GPL-3.0-or-later

import { rememberBrowserTheme } from '../shared/preferences/browserCopy';

export type Theme = 'light' | 'dark';

/**
 * Browser storage key of the theme choice. The `swr.` prefix is shared by every key the interface
 * stores. `public/theme-init.js` reads the same key before the first paint and must match.
 */
export const THEME_STORAGE_KEY = 'swr.theme';

/** Any stored value other than `dark` means light, the default. */
export function parseTheme(value: unknown): Theme {
  return value === 'dark' ? 'dark' : 'light';
}

export function readTheme(): Theme {
  try {
    return parseTheme(window.localStorage.getItem(THEME_STORAGE_KEY));
  } catch {
    // Storage blocked or unavailable: the default theme applies.
    return 'light';
  }
}

/** Sets the theme of the page without storing it. */
export function applyTheme(theme: Theme): void {
  document.documentElement.dataset.theme = theme;
}

/**
 * Applies the theme and keeps the choice in the browser. Used where no preference service runs (the
 * public gallery); the browser copy of the preferences follows it, so `theme-init.js` agrees.
 */
export function setTheme(theme: Theme): void {
  applyTheme(theme);
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, theme);
  } catch {
    // Storage blocked: the choice applies to this page only.
  }
  rememberBrowserTheme(theme);
}

/** Theme currently applied to the page. */
export function currentTheme(): Theme {
  return parseTheme(document.documentElement.dataset.theme);
}
