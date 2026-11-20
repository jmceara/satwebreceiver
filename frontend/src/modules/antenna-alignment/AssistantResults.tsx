// SPDX-License-Identifier: GPL-3.0-or-later

import { ClipboardList } from 'lucide-react';
import { useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { AlignmentEntry } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Badge } from '../../components/Badge';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { MISSING_VALUE } from '../../components/Value';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { bestOf, sessionEntries, type ScoredEntry } from './assistantModel';
import { wordOf } from './fieldQuality';

export type ResultsApi = Pick<ApiClient, 'getAlignmentLog'>;

/** The positions recorded in this session, scored, and the best of them. */
export function useSessionResults(api: ResultsApi, satellite: string | null, startedAt: string | null, reloadKey: number) {
  const load = useCallback(
    // `reloadKey` changes when a step that records or finishes is opened: the log is read again then.
    (signal: AbortSignal) => api.getAlignmentLog({ signal }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, reloadKey],
  );
  const log = useRequest(load);
  const scored = sessionEntries(log.data?.entries ?? [], satellite, startedAt);
  return { log, scored, best: bestOf(scored) };
}

function useDegrees() {
  const { t, formatNumber } = useI18n();
  return (value: number | null) => (value === null ? MISSING_VALUE : t('antennaAlignment.log.degrees', { value: formatNumber(value) }));
}

/** The quality of an entry in words and numbers, with where it comes from; a dash when it has none. */
export function QualityText({ item }: { readonly item: ScoredEntry }) {
  const { t } = useI18n();
  if (item.percent === null || item.source === null) return <>{MISSING_VALUE}</>;
  return (
    <>
      {t('antennaAlignment.assistant.results.quality', {
        percent: item.percent,
        word: t(`antennaAlignment.field.words.${wordOf(item.percent)}` as TranslationKey),
        source: t(`antennaAlignment.assistant.results.sources.${item.source}` as TranslationKey),
      })}
    </>
  );
}

function time(entry: AlignmentEntry, t: ReturnType<typeof useI18n>['formatDateTime']): string {
  const date = new Date(entry.recordedAt);
  return Number.isNaN(date.getTime()) ? entry.recordedAt : t(date, 'utc');
}

interface TableProps {
  readonly scored: readonly ScoredEntry[];
  readonly best: ScoredEntry | null;
}

/** The comparison table of the recorded positions: newest first, each with its quality, the best marked in words. */
export function ResultsTable({ scored, best }: TableProps) {
  const { t, formatDateTime } = useI18n();
  const degrees = useDegrees();
  if (scored.length === 0) {
    return (
      <EmptyState icon={ClipboardList} title={t('antennaAlignment.assistant.results.emptyTitle')}>
        {t('antennaAlignment.assistant.results.emptyText')}
      </EmptyState>
    );
  }
  return (
    <div className="alignment-scroll">
      <table className="alignment-table" data-testid="results-table">
        <caption className="visually-hidden">{t('antennaAlignment.assistant.results.caption')}</caption>
        <thead>
          <tr>
            <th scope="col">{t('antennaAlignment.log.time')}</th>
            <th scope="col">{t('antennaAlignment.log.azimuth')}</th>
            <th scope="col">{t('antennaAlignment.log.elevation')}</th>
            <th scope="col">{t('antennaAlignment.log.skew')}</th>
            <th scope="col">{t('antennaAlignment.assistant.results.qualityColumn')}</th>
            <th scope="col">{t('antennaAlignment.log.notes')}</th>
          </tr>
        </thead>
        <tbody>
          {scored.map((item) => (
            <tr key={item.entry.id} data-testid={`result-${String(item.entry.id)}`} data-best={best?.entry.id === item.entry.id ? 'true' : 'false'}>
              <td>{time(item.entry, formatDateTime)}</td>
              <td>{degrees(item.entry.azimuthDeg)}</td>
              <td>{degrees(item.entry.elevationDeg)}</td>
              <td>{degrees(item.entry.skewDeg)}</td>
              <td>
                <QualityText item={item} />
                {best?.entry.id === item.entry.id && (
                  <>
                    {' '}
                    <Badge tone="success">{t('antennaAlignment.assistant.results.bestBadge')}</Badge>
                  </>
                )}
              </td>
              <td>{item.entry.notes === '' ? MISSING_VALUE : item.entry.notes}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Shows the load error of the log, or a loader, or nothing when the log is read. */
export function ResultsStatus({ log }: { readonly log: ReturnType<typeof useSessionResults>['log'] }) {
  if (log.status === 'error') return <ErrorBlock error={log.error} onRetry={log.reload} />;
  if (log.data === null) return <LoadingIndicator />;
  return null;
}
