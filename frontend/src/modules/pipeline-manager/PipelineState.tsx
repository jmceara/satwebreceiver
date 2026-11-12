// SPDX-License-Identifier: GPL-3.0-or-later

import type { PipelineReason, PipelineState } from '../../api/types';
import { StateBadge } from '../../components/StateBadge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/**
 * Translated text of a reason: the text of its translation key with the stage and the attempt it
 * mentions, or its code when the key is not known.
 */
export function useReasonText(): (reason: PipelineReason) => string {
  const { t, has } = useI18n();
  return (reason) =>
    has(reason.key)
      ? t(reason.key as TranslationKey, { stage: reason.stage ?? '—', attempt: reason.attempt ?? 0 })
      : reason.code;
}

/** A moment as text: the time in UTC, or the text as received when it is not a valid date. */
export function useTimeText(): (time: string) => string {
  const { formatDateTime } = useI18n();
  return (time) => {
    const date = new Date(time);
    return Number.isNaN(date.getTime()) ? time : formatDateTime(date, 'utc');
  };
}

/**
 * The state of an instance or a stage with the standard state badge: the text is the exact state
 * name, and its reason is shown next to it.
 */
export function PipelineStateBadge({ state }: { readonly state: PipelineState }) {
  const { t } = useI18n();
  const reasonText = useReasonText();
  const text = state.reason === null ? null : reasonText(state.reason);
  switch (state.name) {
    case 'Warning':
    case 'Error':
      return <StateBadge state={state.name} reason={text ?? t('pipelines.noReason')} />;
    default:
      return (
        <span className="pipeline-state">
          <StateBadge state={state.name} />
          {text !== null && <span className="state-reason">{text}</span>}
        </span>
      );
  }
}
