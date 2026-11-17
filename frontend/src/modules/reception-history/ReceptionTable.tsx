// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp } from 'lucide-react';
import { Link } from 'react-router';

import type { Reception } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Icon } from '../../components/Icon';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { durationMs, endKey, endTone, formatDuration } from './receptionHistory';

interface ReceptionTableProps {
  readonly items: readonly Reception[];
  /** The time now on the server's clock, in milliseconds: the end of a reception in progress. */
  readonly now: number;
  readonly order: 'asc' | 'desc';
  readonly onReverse: () => void;
  /** The address of the detail of a reception. */
  readonly detailTo: (id: string) => string;
}

/** The end badge: the text says how it ended, the color only helps. */
export function EndBadge({ reception }: { readonly reception: Pick<Reception, 'inProgress' | 'endReason'> }) {
  const { t } = useI18n();
  return <Badge tone={endTone(reception)}>{t(`receptionHistory.end.${endKey(reception)}`)}</Badge>;
}

/** The mark of a reception whose samples came from an IQ file. */
export function PlaybackBadge() {
  const { t } = useI18n();
  return (
    <Badge tone="identity" title={t('receptionHistory.playbackHelp')}>
      {t('receptionHistory.playback')}
    </Badge>
  );
}

/** The end of a reception: its time, "in progress", or unknown (never invented). */
export function EndTime({ reception }: { readonly reception: Reception }) {
  const { t, formatDateTime } = useI18n();
  if (reception.inProgress) return <span>{t('receptionHistory.inProgress')}</span>;
  if (reception.endedAt === null) {
    return (
      <span>
        <Value value={null} />
        <span className="visually-hidden">{t('receptionHistory.noEndHelp')}</span>
      </span>
    );
  }
  return (
    <span>
      <time dateTime={reception.endedAt}>{formatDateTime(new Date(reception.endedAt), 'utc')}</time>
      {reception.endedAtIsCheckpoint && <span className="reception-note">{t('receptionHistory.lastCheckpoint')}</span>}
    </span>
  );
}

/** The duration of a reception, "—" when it cannot be told. */
export function Duration({ reception, now }: { readonly reception: Reception; readonly now: number }) {
  const ms = durationMs(reception, now);
  return <Value value={ms === null ? null : formatDuration(ms)} />;
}

/**
 * The table of the history. Real table semantics: a caption, column headers with `scope`, the start
 * time of each row is the link to its detail, and the sort of the start column is a button with
 * `aria-sort` on its header. The result is a badge with text.
 */
export function ReceptionTable({ items, now, order, onReverse, detailTo }: ReceptionTableProps) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const unknown = t('receptionHistory.unknown');
  return (
    <div className="reception-table-wrap">
      <table className="reception-table">
        <caption className="visually-hidden">{t('receptionHistory.listLabel')}</caption>
        <thead>
          <tr>
            <th scope="col" aria-sort={order === 'desc' ? 'descending' : 'ascending'}>
              <button
                type="button"
                className="reception-sort"
                title={t(order === 'desc' ? 'receptionHistory.sort.newest' : 'receptionHistory.sort.oldest')}
                onClick={onReverse}
              >
                {t('receptionHistory.columns.start')}
                <Icon icon={order === 'desc' ? ArrowDown : ArrowUp} />
                <span className="visually-hidden">
                  {t(order === 'desc' ? 'receptionHistory.sort.newest' : 'receptionHistory.sort.oldest')}
                </span>
              </button>
            </th>
            <th scope="col">{t('receptionHistory.columns.end')}</th>
            <th scope="col">{t('receptionHistory.columns.duration')}</th>
            <th scope="col">{t('receptionHistory.columns.satellite')}</th>
            <th scope="col">{t('receptionHistory.columns.pipeline')}</th>
            <th scope="col">{t('receptionHistory.columns.result')}</th>
            <th scope="col" className="reception-number">
              {t('receptionHistory.columns.products')}
            </th>
          </tr>
        </thead>
        <tbody>
          {items.map((reception) => {
            const started = formatDateTime(new Date(reception.startedAt), 'utc');
            return (
              <tr key={reception.id}>
                <th scope="row" className="reception-start">
                  <Link to={detailTo(reception.id)} aria-label={t('receptionHistory.open', { time: started })}>
                    <time dateTime={reception.startedAt}>{started}</time>
                  </Link>
                </th>
                <td>
                  <EndTime reception={reception} />
                </td>
                <td className="reception-mono">
                  <Duration reception={reception} now={now} />
                </td>
                <td>
                  {reception.satellite ?? unknown}
                  {reception.source.playback && <PlaybackBadge />}
                </td>
                <td>
                  <code>{reception.pipeline}</code>
                </td>
                <td>
                  <EndBadge reception={reception} />
                </td>
                <td className="reception-number reception-mono">{formatNumber(reception.productCount)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
