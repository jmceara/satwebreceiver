// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The mode of the reception setup (ADR-023): `simple`, the default, asks for the receiver, the
 * satellite and the products folder; `advanced` is the SDR and Pipelines editors. The mode is a
 * preference of the viewer kept in the browser, not a station setting: it changes nothing on the
 * station, and both modes edit the same settings.
 */
export type ReceptionMode = 'simple' | 'advanced';

/** Browser storage key of the mode (the `swr.` rule of docs/frontend/i18n.md). */
export const MODE_STORAGE_KEY = 'swr.receptionMode';

/** Any stored value other than `advanced` means `simple`, the default. */
export function parseMode(value: unknown): ReceptionMode {
  return value === 'advanced' ? 'advanced' : 'simple';
}

export function readMode(): ReceptionMode {
  try {
    return parseMode(window.localStorage.getItem(MODE_STORAGE_KEY));
  } catch {
    // Storage blocked or unavailable: the default mode applies.
    return 'simple';
  }
}

/** Keeps the choice in the browser. */
export function storeMode(mode: ReceptionMode): void {
  try {
    window.localStorage.setItem(MODE_STORAGE_KEY, mode);
  } catch {
    // Storage blocked: the choice applies to this page only.
  }
}

/** The sections of the advanced mode, replaced by `reception` in the simple one. */
export const ADVANCED_SECTIONS: readonly string[] = ['sdr', 'pipelines'];

/** The section that holds the simple setup. */
export const RECEPTION_SECTION = 'reception';
