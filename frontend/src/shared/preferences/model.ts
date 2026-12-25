// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The interface preferences of a person (ADR-044, decisions 2 and 4): the names are the stable
 * stored identifiers, the shape is `docs/frontend/schemas/ui-preferences.schema.json`. Neither the
 * interface mode (ADR-026) nor the collection layout style (ADR-038) is part of it.
 */

export const SCHEMA_VERSION = 1;

/** The dashboard styles; the first is the built-in default (the letters of the mockups are only for documents). */
export const DASHBOARD_STYLES = ['widgets-story', 'clean-analytics', 'mission-control', 'signal-chain'] as const;
export type DashboardStyle = (typeof DASHBOARD_STYLES)[number];

/**
 * The styles this version draws. The others are named in the choosers, disabled and marked *coming soon*; a person or a station that
 * chose one of them sees the built-in default until it exists. The task of each style adds it here (411, 412; 414 is to come).
 */
export const DRAWN_STYLES: ReadonlySet<DashboardStyle> = new Set(['widgets-story', 'clean-analytics', 'mission-control', 'signal-chain']);

/** The style that is drawn for a choice. */
export function drawnStyle(chosen: DashboardStyle): DashboardStyle {
  return DRAWN_STYLES.has(chosen) ? chosen : 'widgets-story';
}

/** `system` follows the colour scheme of the browser. */
export const THEME_CHOICES = ['light', 'dark', 'system'] as const;
export type ThemeChoice = (typeof THEME_CHOICES)[number];

export const DENSITIES = ['comfortable', 'compact'] as const;
export type Density = (typeof DENSITIES)[number];

/** The menu variants; the first is the built-in default and `classic` is the menu before ADR-044. */
export const MENU_VARIANTS = ['story', 'analytics', 'mission', 'signal', 'classic'] as const;
export type MenuVariant = (typeof MENU_VARIANTS)[number];

/** The default layouts of a style. */
export const DASHBOARD_PRESETS = ['owner', 'operator', 'minimal'] as const;
export type DashboardPreset = (typeof DASHBOARD_PRESETS)[number];

/** The four choices a person makes; `null` or an absent key means use the station default. */
export const CHOICE_KEYS = ['dashboardStyle', 'theme', 'density', 'menuVariant'] as const;
export type ChoiceKey = (typeof CHOICE_KEYS)[number];

export const CHOICES = {
  dashboardStyle: DASHBOARD_STYLES,
  theme: THEME_CHOICES,
  density: DENSITIES,
  menuVariant: MENU_VARIANTS,
} as const satisfies Record<ChoiceKey, readonly string[]>;

/** The menu part of the document (pins, the collapsed rail and the open groups). */
export interface MenuPreferences {
  readonly pins?: readonly string[] | null;
  readonly collapsed?: boolean;
  readonly openGroups?: readonly string[] | null;
}

/**
 * The document the server keeps for a person. The layout of each style (`dashboards`) belongs to the
 * widget engine (task 408), which validates it with its registry; here it is kept as it is.
 */
export interface UiPreferences {
  readonly schemaVersion: typeof SCHEMA_VERSION;
  readonly dashboardStyle?: DashboardStyle | null;
  readonly theme?: ThemeChoice | null;
  readonly density?: Density | null;
  readonly menuVariant?: MenuVariant | null;
  readonly menu?: MenuPreferences;
  readonly dashboards?: Readonly<Record<string, unknown>>;
}

/** What `update` takes: the four choices, the menu and the layout of whole styles. */
export interface PreferencesPatch {
  readonly dashboardStyle?: DashboardStyle | null;
  readonly theme?: ThemeChoice | null;
  readonly density?: Density | null;
  readonly menuVariant?: MenuVariant | null;
  readonly menu?: MenuPreferences;
  /** The layout of the styles named; the other styles are not touched. */
  readonly dashboards?: Readonly<Record<string, unknown>>;
}

/** The administrator defaults, as the server sends them. */
export interface StationDefaults {
  readonly dashboardStyle: string;
  readonly dashboardPreset: string;
  readonly theme: string;
  readonly density: string;
  readonly menuVariant: string;
}

/** What applies when nobody chose and the administrator did not either. */
export const BUILT_IN_DEFAULTS: StationDefaults = {
  dashboardStyle: 'widgets-story',
  dashboardPreset: 'owner',
  theme: 'light',
  density: 'style',
  menuVariant: 'story',
};

/** The values in use: the person's, else the administrator's, else the built-in one. */
export interface EffectivePreferences {
  readonly dashboardStyle: DashboardStyle;
  readonly theme: ThemeChoice;
  /** `null`: the density of the dashboard style. */
  readonly density: Density | null;
  readonly menuVariant: MenuVariant;
  readonly dashboardPreset: DashboardPreset;
}

function pick<T extends string>(names: readonly T[], value: unknown): T | null {
  return names.find((name) => name === value) ?? null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function names(value: unknown): readonly string[] | null | undefined {
  if (value === null) return null;
  if (!Array.isArray(value)) return undefined;
  const items = value.filter((item): item is string => typeof item === 'string' && /^[a-z][a-z0-9-]{0,39}$/.test(item));
  return [...new Set(items)];
}

/**
 * A document read from the server or from the browser copy, reduced to what the interface
 * understands: an unknown key or value is dropped, never trusted. `null` when it is not a document
 * of this version.
 */
export function sanitize(value: unknown): UiPreferences | null {
  if (!isRecord(value) || value['schemaVersion'] !== SCHEMA_VERSION) return null;
  const result: Record<string, unknown> = { schemaVersion: SCHEMA_VERSION };
  for (const key of CHOICE_KEYS) {
    if (!(key in value)) continue;
    const raw = value[key];
    const choice = raw === null ? null : pick(CHOICES[key], raw);
    if (raw === null || choice !== null) result[key] = choice;
  }
  const menu = value['menu'];
  if (isRecord(menu)) {
    const kept: Record<string, unknown> = {};
    const pins = names(menu['pins']);
    if (pins !== undefined) kept['pins'] = pins;
    const groups = names(menu['openGroups']);
    if (groups !== undefined) kept['openGroups'] = groups;
    if (typeof menu['collapsed'] === 'boolean') kept['collapsed'] = menu['collapsed'];
    result['menu'] = kept;
  }
  const dashboards = value['dashboards'];
  if (isRecord(dashboards)) {
    const kept: Record<string, unknown> = {};
    for (const style of DASHBOARD_STYLES) {
      if (isRecord(dashboards[style])) kept[style] = dashboards[style];
    }
    result['dashboards'] = kept;
  }
  return result as unknown as UiPreferences;
}

/** The value in use for each choice. `legacyTheme` is an explicit theme of this browser from before the server kept one. */
export function effectiveOf(
  document: UiPreferences | null,
  defaults: StationDefaults | null,
  legacyTheme: 'light' | 'dark' | null = null,
): EffectivePreferences {
  const station = defaults ?? BUILT_IN_DEFAULTS;
  return {
    dashboardStyle: document?.dashboardStyle ?? pick(DASHBOARD_STYLES, station.dashboardStyle) ?? 'widgets-story',
    theme: document?.theme ?? legacyTheme ?? pick(THEME_CHOICES, station.theme) ?? 'light',
    density: document?.density ?? pick(DENSITIES, station.density),
    menuVariant: document?.menuVariant ?? pick(MENU_VARIANTS, station.menuVariant) ?? 'story',
    dashboardPreset: pick(DASHBOARD_PRESETS, station.dashboardPreset) ?? 'owner',
  };
}

/** The station defaults as the server sent them, kept only when every name is one this build knows. */
export function sanitizeDefaults(value: unknown): StationDefaults | null {
  if (!isRecord(value)) return null;
  const text = (key: string) => (typeof value[key] === 'string' ? value[key] : null);
  const [style, preset, theme, density, menu] = [
    text('dashboardStyle'),
    text('dashboardPreset'),
    text('theme'),
    text('density'),
    text('menuVariant'),
  ];
  if (style === null || preset === null || theme === null || density === null || menu === null) return null;
  return { dashboardStyle: style, dashboardPreset: preset, theme, density, menuVariant: menu };
}
