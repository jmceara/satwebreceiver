// SPDX-License-Identifier: GPL-3.0-or-later

import type { PluginReason } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/** Translated summary of a reason code; the backend's technical text when the code is not known. */
export function useReasonText(): (reason: PluginReason) => string {
  const { t, has } = useI18n();
  return (reason) => {
    const key = `plugins.reason.${reason.code.replace(/^plugin\./u, '')}`;
    return has(key) ? t(key as TranslationKey) : reason.message;
  };
}
