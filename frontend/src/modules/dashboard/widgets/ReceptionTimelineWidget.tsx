// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import type { HistoryPoint } from '../../../api/metricsHistory';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useI18n } from '../../../i18n/useI18n';
import { counterIncreases } from '../../../shared/charts/historyModel';
import { ChartLine } from 'lucide-react';
import { useHistory } from '../data/PageData';
import { HistoryGate } from './HistoryGate';

/** The series the timeline counts: the images the pipelines reconstructed. */
export const TIMELINE_SERIES = 'pipeline.images_received';
export const HOURS = 24;
const HOUR = 3600;

export interface HourBucket {
  /** Start of the hour, Unix seconds (UTC). */
  readonly start: number;
  /** Images counted in the hour; `null` when the history has no value for any step of it. */
  readonly images: number | null;
}

/**
 * The images received in each of the last 24 hours, from the increase of a counter in each step of the history. A step with
 * no value (a gap, or a restart of the counter) adds nothing; an hour with no step that has a value is `null`, never zero.
 */
export function hourlyImages(points: readonly HistoryPoint[], now: number): readonly HourBucket[] {
  const increases = counterIncreases(points);
  const last = Math.floor(now / HOUR) * HOUR;
  const buckets: { start: number; images: number | null }[] = [];
  for (let index = HOURS - 1; index >= 0; index -= 1) buckets.push({ start: last - index * HOUR, images: null });
  increases.times.forEach((time, step) => {
    const value = increases.values[step] ?? null;
    if (value === null) return;
    const bucket = buckets.find((candidate) => time >= candidate.start && time < candidate.start + HOUR);
    if (bucket !== undefined) bucket.images = (bucket.images ?? 0) + value;
  });
  return buckets;
}

const WIDTH = 480;
const HEIGHT = 120;
const BAR_GAP = 3;

function Timeline() {
  const { t, formatNumber } = useI18n();
  const history = useHistory([TIMELINE_SERIES], '24h');
  const answer = history.series.get(TIMELINE_SERIES);
  const to = history.to;
  const buckets = useMemo(() => (answer === undefined || to === null ? [] : hourlyImages(answer.points, to)), [answer, to]);

  if (history.status === 'error' && answer === undefined) return <ErrorBlock error={history.error} onRetry={history.retry} />;
  if (answer === undefined) return <LoadingIndicator />;
  if (answer.kind === null) {
    return (
      <EmptyState icon={ChartLine} title={t('receptionTimeline.emptyTitle')}>
        {t('charts.missing', { names: TIMELINE_SERIES })}
      </EmptyState>
    );
  }
  const total = buckets.reduce((sum, bucket) => sum + (bucket.images ?? 0), 0);
  const known = buckets.some((bucket) => bucket.images !== null);
  if (!known) {
    return (
      <EmptyState icon={ChartLine} title={t('receptionTimeline.emptyTitle')}>
        {t('receptionTimeline.emptyText')}
      </EmptyState>
    );
  }
  const peak = Math.max(1, ...buckets.map((bucket) => bucket.images ?? 0));
  const slot = WIDTH / HOURS;
  const hourOf = (start: number) => String(new Date(start * 1000).getUTCHours()).padStart(2, '0');
  const summary = t('receptionTimeline.summary', { total: formatNumber(total), peak: formatNumber(peak) });

  return (
    <div className="timeline">
      <p className="timeline-summary">{summary}</p>
      <svg className="timeline-chart" viewBox={`0 0 ${String(WIDTH)} ${String(HEIGHT + 18)}`} role="img" aria-label={summary}>
        {buckets.map((bucket, index) => {
          const height = bucket.images === null ? 0 : Math.max(bucket.images === 0 ? 0 : 2, (bucket.images / peak) * HEIGHT);
          return (
            <g key={bucket.start}>
              <rect
                className="timeline-bar"
                data-empty={bucket.images === null ? 'unknown' : bucket.images === 0 ? 'none' : 'images'}
                x={index * slot + BAR_GAP / 2}
                y={HEIGHT - height}
                width={slot - BAR_GAP}
                height={height}
                rx={2}
              >
                <title>{t('receptionTimeline.hour', { hour: hourOf(bucket.start), images: bucket.images === null ? '—' : formatNumber(bucket.images) })}</title>
              </rect>
              {index % 6 === 0 && (
                <text className="timeline-label" x={index * slot + slot / 2} y={HEIGHT + 14} textAnchor="middle">
                  {hourOf(bucket.start)}
                </text>
              )}
            </g>
          );
        })}
      </svg>
      <p className="timeline-note">{t('receptionTimeline.note')}</p>
      <table className="visually-hidden">
        <caption>{t('receptionTimeline.tableCaption')}</caption>
        <thead>
          <tr>
            <th scope="col">{t('receptionTimeline.hourColumn')}</th>
            <th scope="col">{t('receptionTimeline.imagesColumn')}</th>
          </tr>
        </thead>
        <tbody>
          {buckets.map((bucket) => (
            <tr key={bucket.start}>
              <th scope="row">{hourOf(bucket.start)}</th>
              <td>{bucket.images === null ? '—' : formatNumber(bucket.images)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/**
 * Images for each hour of the last 24 (task 410), from the history of the images the pipelines received. Hours are UTC. An hour the
 * station has no value for is drawn as no bar and listed as a dash, not as zero images.
 */
export default function ReceptionTimelineWidget() {
  return <HistoryGate>{() => <Timeline />}</HistoryGate>;
}
