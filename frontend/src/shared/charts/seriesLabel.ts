// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/** The key of the translated name of a measurement: `pipeline.mer_db` is `metrics.label.pipeline_mer_db`. */
export function labelKeyOf(name: string): string {
  return `metrics.label.${name.replace(/\./g, '_')}`;
}

/**
 * The translated name of a measurement. A measurement without a translation is shown under its own name, which is
 * stable and is what the station and its documentation call it; nothing is invented.
 */
export function useSeriesLabel(): (name: string) => string {
  const { t, has } = useI18n();
  return useCallback(
    (name) => {
      const key = labelKeyOf(name);
      return has(key) ? t(key as TranslationKey) : name;
    },
    [t, has],
  );
}
