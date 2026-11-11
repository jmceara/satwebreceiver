// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect } from 'react';

import { api } from '../api';
import { isLanguage, LANGUAGE_STORAGE_KEY } from './language';
import { useI18n } from './useI18n';

function hasLocalChoice(): boolean {
  try {
    return window.localStorage.getItem(LANGUAGE_STORAGE_KEY) !== null;
  } catch {
    return false;
  }
}

/**
 * Takes the language stored on the server (`interface.language`) when this browser has no choice of
 * its own yet, so every browser that opens a station shows the language the operator configured.
 * A failure to read it changes nothing: the interface keeps its default.
 */
export function useServerLanguage(): void {
  const { setLanguage } = useI18n();
  useEffect(() => {
    if (hasLocalChoice()) return;
    const controller = new AbortController();
    api.getConfig({ signal: controller.signal }).then(
      (document) => {
        const interfaceSection = document.settings['interface'];
        const language =
          typeof interfaceSection === 'object' && interfaceSection !== null
            ? (interfaceSection as Record<string, unknown>)['language']
            : undefined;
        if (!controller.signal.aborted && isLanguage(language)) setLanguage(language);
      },
      () => undefined,
    );
    return () => {
      controller.abort();
    };
  }, [setLanguage]);
}
