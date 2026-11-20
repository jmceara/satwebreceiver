// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';
import type { TranslationKey } from '../../i18n/catalog';
import { qualityOf, wordOf } from './fieldQuality';
import { useAlignmentSignal, type AlignmentSignalServices } from './useAlignmentSignal';

/**
 * The signal the next recorded position will carry, while the recording step is open. The server takes the spectrum reading only
 * while somebody watches the device, so this keeps the spectrum measuring (the same subscription as the Signal page) and shows
 * the quality the entry would get. Without an open receiver it says that a position recorded now has no reading.
 */
export function LiveQuality({ services, device }: { readonly services: AlignmentSignalServices; readonly device: string | null }) {
  const { t } = useI18n();
  const state = useAlignmentSignal(services, device, 0);
  if (device === null) return <p className="field-note" data-testid="live-none">{t('antennaAlignment.assistant.live.noReceiver')}</p>;
  const score = qualityOf(state.signal, state.decoderSynchronized);
  if (score === null) return <p className="field-note" data-testid="live-none">{t('antennaAlignment.assistant.live.none')}</p>;
  return (
    <p role="status" data-testid="live-quality">
      {t('antennaAlignment.assistant.live.reading', {
        percent: score.percent,
        word: t(`antennaAlignment.field.words.${wordOf(score.percent)}` as TranslationKey),
        source: t(`antennaAlignment.assistant.results.sources.${score.source}` as TranslationKey),
      })}
    </p>
  );
}
