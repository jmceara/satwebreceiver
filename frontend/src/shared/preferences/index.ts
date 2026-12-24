// SPDX-License-Identifier: GPL-3.0-or-later

export { PreferencesProvider, PreferencesSessionBridge } from './PreferencesProvider';
export { useOptionalPreferencesService, useUiPreferences, PreferencesContext } from './context';
export type { UiPreferences as UiPreferencesApi } from './context';
export { PreferencesService, RETRY_DELAY_MS, SEND_DELAY_MS, applyPending } from './service';
export type { PreferencesConflict, PreferencesState, PreferencesStatus } from './service';
export { COPY_KEY, LEGACY_THEME_KEY, readCopy, rememberBrowserTheme } from './browserCopy';
export * from './model';
