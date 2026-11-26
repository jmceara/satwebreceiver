// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The layout style of the list screens (ADR-038): a preference of the viewer kept in the browser.
 * `auto` follows the window: `levels` up to the drawer breakpoint, `list-detail` above it.
 */
export type LayoutStyleChoice = 'auto' | 'list-detail' | 'table-panel' | 'item-page' | 'levels';

/** The four styles a screen is actually drawn in. */
export type LayoutStyle = Exclude<LayoutStyleChoice, 'auto'>;

/** Browser storage key of the choice (the `swr.` rule of docs/frontend/i18n.md). */
export const LAYOUT_STYLE_KEY = 'swr.layoutStyle';

/** The choices in the order the option lists them. */
export const LAYOUT_STYLE_CHOICES: readonly LayoutStyleChoice[] = ['auto', 'list-detail', 'table-panel', 'item-page', 'levels'];

/** Any stored value that is not one of the five means `auto`. */
export function parseLayoutStyleChoice(value: unknown): LayoutStyleChoice {
  return LAYOUT_STYLE_CHOICES.find((choice) => choice === value) ?? 'auto';
}

/** The stored choice; blocked or unavailable storage means `auto`. */
export function readLayoutStyleChoice(): LayoutStyleChoice {
  try {
    return parseLayoutStyleChoice(window.localStorage.getItem(LAYOUT_STYLE_KEY));
  } catch {
    return 'auto';
  }
}

/** Keeps the choice in the browser; with storage blocked it lasts for this page only. */
export function storeLayoutStyleChoice(choice: LayoutStyleChoice): void {
  try {
    window.localStorage.setItem(LAYOUT_STYLE_KEY, choice);
  } catch {
    // Storage blocked: the choice applies to this page only.
  }
}

/** The style in use: an explicit choice as it is, `auto` by the width of the window. */
export function resolveLayoutStyle(choice: LayoutStyleChoice, narrow: boolean): LayoutStyle {
  if (choice !== 'auto') return choice;
  return narrow ? 'levels' : 'list-detail';
}
