// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The interface mode of the whole application (ADR-026, extending ADR-023): `simple`, the default,
 * shows what a person needs to receive and look at satellite images; `advanced` shows every
 * setting, editor and tool. It is a preference of the viewer kept in the browser, not a station
 * setting: switching it changes and loses no setting.
 */
export type InterfaceMode = 'simple' | 'advanced';

/** Browser storage key of the mode (the `swr.` rule of docs/frontend/i18n.md). */
export const INTERFACE_MODE_KEY = 'swr.interfaceMode';

/** The key of the reception-only mode of task 234, read once as a fallback and then removed. */
export const LEGACY_MODE_KEY = 'swr.receptionMode';

/** Any stored value other than `advanced` means `simple`, the default. */
export function parseInterfaceMode(value: unknown): InterfaceMode {
  return value === 'advanced' ? 'advanced' : 'simple';
}

/**
 * The stored mode. A browser that only has the key of task 234 keeps its choice: the value moves to
 * the new key. Blocked or unavailable storage leaves the default, Simple.
 */
export function readInterfaceMode(): InterfaceMode {
  try {
    const storage = window.localStorage;
    const stored = storage.getItem(INTERFACE_MODE_KEY);
    if (stored !== null) return parseInterfaceMode(stored);
    const legacy = storage.getItem(LEGACY_MODE_KEY);
    if (legacy === null) return 'simple';
    const mode = parseInterfaceMode(legacy);
    try {
      storage.setItem(INTERFACE_MODE_KEY, mode);
      storage.removeItem(LEGACY_MODE_KEY);
    } catch {
      // Writing is blocked: the old key keeps the choice and is read again next time.
    }
    return mode;
  } catch {
    return 'simple';
  }
}

/** Keeps the choice in the browser; with storage blocked it lasts for this page only. */
export function storeInterfaceMode(mode: InterfaceMode): void {
  try {
    window.localStorage.setItem(INTERFACE_MODE_KEY, mode);
  } catch {
    // Storage blocked: the choice applies to this page only.
  }
}

/** Whether something of the given mode is shown in the current one: simple things always are. */
export function shownIn(current: InterfaceMode, of: InterfaceMode): boolean {
  return of === 'simple' || current === 'advanced';
}
