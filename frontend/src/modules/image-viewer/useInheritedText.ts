// SPDX-License-Identifier: GPL-3.0-or-later

import type { DerivedSource } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import { reasonKey } from './mapLayers';

/** The words for what a derived version inherits from its sources (task 292). */
export interface InheritedText {
  /** The source as the operator knows it: its channel, or "a source of this version" when it has none. */
  readonly source: (source: DerivedSource) => string;
  /** A reason of the server, translated when this interface knows it, else as the server wrote it. */
  readonly reason: (reason: string) => string;
}

export function useInheritedText(): InheritedText {
  const { t } = useI18n();
  return {
    source: (source) =>
      source.channel === null ? t('viewer.inherited.unnamed') : t('viewer.inherited.channel', { channel: source.channel }),
    reason: (reason) => {
      const key = reasonKey(reason);
      return key === null ? reason : t(key);
    },
  };
}
