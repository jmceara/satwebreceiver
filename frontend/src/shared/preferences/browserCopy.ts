// SPDX-License-Identifier: GPL-3.0-or-later

import {
  BUILT_IN_DEFAULTS,
  CHOICES,
  sanitize,
  sanitizeDefaults,
  type Density,
  type EffectivePreferences,
  type StationDefaults,
  type ThemeChoice,
  type UiPreferences,
} from './model';

/** Browser storage key of the copy (the `swr.` rule of docs/frontend/i18n.md). `public/theme-init.js` reads it too and must match. */
export const COPY_KEY = 'swr.uiPreferences';

/** The key the theme was kept under before the server kept it; it still holds the resolved `light` or `dark`. */
export const LEGACY_THEME_KEY = 'swr.theme';

/** What `theme-init.js` needs before the first paint, and what the interface needs to start. */
export interface CopyEffective {
  readonly theme: ThemeChoice;
  readonly dashboardStyle: string;
  readonly density: Density | null;
  readonly menuVariant: string;
}

/**
 * The browser copy of the preferences (ADR-044, decision 4): the last effective values, the document,
 * its revision, the user it belongs to and the keys changed here but not yet sent. It serves the first
 * paint, the sign-in page and a lost connection.
 */
export interface BrowserCopy {
  /** Name of the user the document belongs to; `null` while the browser has never seen a signed-in user. */
  readonly user: string | null;
  readonly revision: number | null;
  readonly document: UiPreferences | null;
  readonly defaults: StationDefaults | null;
  /** `theme`, `dashboardStyle`, `density`, `menuVariant`, `menu` or `dashboards.<style>`. */
  readonly pending: readonly string[];
  /** An explicit theme of this browser from before the server kept one; counts until the person chooses. */
  readonly legacyTheme: 'light' | 'dark' | null;
  readonly effective: CopyEffective;
}

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function legacyTheme(): 'light' | 'dark' | null {
  try {
    const value = storage()?.getItem(LEGACY_THEME_KEY);
    return value === 'light' || value === 'dark' ? value : null;
  } catch {
    return null;
  }
}

function effectiveOfCopy(value: unknown): CopyEffective | null {
  if (!isRecord(value)) return null;
  const theme = CHOICES.theme.find((name) => name === value['theme']);
  if (theme === undefined) return null;
  return {
    theme,
    dashboardStyle: typeof value['dashboardStyle'] === 'string' ? value['dashboardStyle'] : BUILT_IN_DEFAULTS.dashboardStyle,
    density: CHOICES.density.find((name) => name === value['density']) ?? null,
    menuVariant: typeof value['menuVariant'] === 'string' ? value['menuVariant'] : BUILT_IN_DEFAULTS.menuVariant,
  };
}

/** The copy of this browser; `null` when there is none or it cannot be read (a damaged copy is ignored, never trusted). */
export function readCopy(): BrowserCopy | null {
  let parsed: unknown;
  try {
    const text = storage()?.getItem(COPY_KEY);
    if (text === null || text === undefined) return null;
    parsed = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isRecord(parsed)) return null;
  const effective = effectiveOfCopy(parsed['effective']);
  if (effective === null) return null;
  const user = typeof parsed['user'] === 'string' ? parsed['user'] : null;
  const revision =
    typeof parsed['revision'] === 'number' && Number.isInteger(parsed['revision']) && parsed['revision'] >= 0
      ? parsed['revision']
      : null;
  const pending = Array.isArray(parsed['pending'])
    ? parsed['pending'].filter((key): key is string => typeof key === 'string')
    : [];
  const stored = parsed['legacyTheme'];
  return {
    user,
    revision,
    document: sanitize(parsed['document']),
    defaults: sanitizeDefaults(parsed['defaults']),
    pending,
    legacyTheme: stored === 'light' || stored === 'dark' ? stored : null,
    effective,
  };
}

/** Keeps the copy; with the storage blocked it lasts for this page only. */
export function writeCopy(copy: BrowserCopy): void {
  try {
    storage()?.setItem(COPY_KEY, JSON.stringify(copy));
  } catch {
    // Storage blocked or full: the preferences apply to this page only.
  }
}

/** The copy to start from: the stored one, or an empty one that carries the explicit theme the browser already has. */
export function startingCopy(): BrowserCopy {
  const stored = readCopy();
  if (stored !== null) return stored;
  const legacy = legacyTheme();
  return {
    user: null,
    revision: null,
    document: null,
    defaults: null,
    pending: [],
    legacyTheme: legacy,
    effective: {
      theme: legacy ?? 'light',
      dashboardStyle: BUILT_IN_DEFAULTS.dashboardStyle,
      density: null,
      menuVariant: BUILT_IN_DEFAULTS.menuVariant,
    },
  };
}

/** Keeps `swr.theme` with the resolved `light` or `dark`, as every reader of that key expects. */
export function writeLegacyTheme(theme: 'light' | 'dark'): void {
  try {
    storage()?.setItem(LEGACY_THEME_KEY, theme);
  } catch {
    // Storage blocked: the theme applies to this page only.
  }
}

/**
 * A theme chosen where no service runs (the public gallery): the browser's explicit theme, which
 * `theme-init.js` follows until the person makes a choice that the server keeps.
 */
export function rememberBrowserTheme(theme: 'light' | 'dark'): void {
  const copy = readCopy();
  if (copy === null) return;
  writeCopy({ ...copy, legacyTheme: theme, effective: { ...copy.effective, theme: copy.document?.theme ?? theme } });
}

export type { EffectivePreferences };
