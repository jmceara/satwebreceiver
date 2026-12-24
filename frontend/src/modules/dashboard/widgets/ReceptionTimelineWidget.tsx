// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import type { HistoryPoint } from '../../../api/metricsHistory';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useI18n } from '../../../i18n/useI18n';
import { counterIncreases } from '../../../shared/charts/historyModel';
import { ChartLine } from 'lucide-react';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate } from './HistoryGate';

/** The series the timeline counts: the images the pipelines reconstructed. */
export const TIMELINE_SERIES = 'pipeline.images_received';
export const HOURS = 24;
const HOUR = 3600;

export interface HourBucket {
  /** Start of the hour, Unix seconds (UTC). */
  readonly start: number;
  /** What was counted in the hour; `null` when the history has no value for any step of it. */
  readonly images: number | null;
}

/**
 * The increase of a counter in each of the last 24 hours (the images received, the packets), from the increase of a counter in each step of the history. A step with
 * no value (a gap, or a restart of the counter) adds nothing; an hour with no step that has a value is `null`, never zero.
 */
export function hourlyIncreases(points: readonly HistoryPoint[], now: number): readonly HourBucket[] {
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

const LOST_SERIES = 'pipeline.packets_lost';
const PACKETS_SERIES = 'pipeline.packets_received';
const SERIES = [TIMELINE_SERIES, PACKETS_SERIES, LOST_SERIES];

/** The share of the packets of each hour that arrived, in percent; `null` for an hour without both counts or without packets. */
export function intactPercent(received: readonly HourBucket[], lost: readonly HourBucket[]): readonly (number | null)[] {
  return received.map((bucket, index) => {
    const good = bucket.images;
    const bad = lost[index]?.images ?? null;
    if (good === null || bad === null || good + bad <= 0) return null;
    return (good / (good + bad)) * 100;
  });
}

/** How strong the colour is, percent of the series colour over the surface: the ends of the scale the legend draws. */
const PALE = 14;
const STRONG = 62;
const heat = (fraction: number) => ({ ['--heat' as string]: `${String(Math.round(PALE + (STRONG - PALE) * Math.min(1, Math.max(0, fraction))))}%` });

function Timeline() {
  const { t, formatNumber } = useI18n();
  const { zoom, setZoom } = usePageData();
  const history = useHistory(SERIES, '24h');
  const answer = history.series.get(TIMELINE_SERIES);
  const packets = history.series.get(PACKETS_SERIES);
  const lost = history.series.get(LOST_SERIES);
  const to = history.to;
  const buckets = useMemo(() => (answer === undefined || to === null ? [] : hourlyIncreases(answer.points, to)), [answer, to]);
  const intact = useMemo(
    () => (to === null || packets === undefined || lost === undefined ? [] : intactPercent(hourlyIncreases(packets.points, to), hourlyIncreases(lost.points, to))),
    [packets, lost, to],
  );

  if (history.status === 'error' && answer === undefined) return <ErrorBlock error={history.error} onRetry={history.retry} />;
  if (answer === undefined) return <LoadingIndicator />;
  if (answer.kind === null) {
    return (
      <EmptyState icon={ChartLine} title={t('receptionTimeline.emptyTitle')}>
        {t('charts.missing', { names: TIMELINE_SERIES })}
      </EmptyState>
    );
  }
  if (!buckets.some((bucket) => bucket.images !== null)) {
    return (
      <EmptyState icon={ChartLine} title={t('receptionTimeline.emptyTitle')}>
        {t('receptionTimeline.emptyText')}
      </EmptyState>
    );
  }
  const peak = Math.max(1, ...buckets.map((bucket) => bucket.images ?? 0));
  const shares = intact.filter((value): value is number => value !== null);
  const low = shares.length === 0 ? 0 : Math.floor(Math.min(...shares));
  const high = shares.length === 0 ? 100 : Math.ceil(Math.max(...shares));
  const hourOf = (start: number) => String(new Date(start * 1000).getUTCHours()).padStart(2, '0');

  return (
    <>
      <WidgetHead place="extras">
        <span className="widget-hint">{t('receptionTimeline.hint')}</span>
      </WidgetHead>
      <div className="timeline" role="group" aria-label={t('receptionTimeline.tableCaption')}>
        {buckets.map((bucket, index) => {
          const share = intact[index] ?? null;
          const count = bucket.images === null ? '—' : formatNumber(bucket.images);
          const on = zoom !== null && zoom[0] === bucket.start && zoom[1] === bucket.start + HOUR;
          return (
            <button
              key={bucket.start}
              type="button"
              className="timeline-hour"
              aria-pressed={on}
              aria-label={t(share === null ? 'receptionTimeline.hour' : 'receptionTimeline.hourIntact', { hour: hourOf(bucket.start), images: count, share: share === null ? '' : formatNumber(Math.round(share)) })}
              onClick={() => {
                setZoom(on ? null : [bucket.start, bucket.start + HOUR], '24h');
              }}
            >
              <span className="timeline-column">
                <span
                  className="timeline-bar"
                  data-empty={bucket.images === null ? 'unknown' : bucket.images === 0 ? 'none' : 'images'}
                  style={{ height: `${String(((bucket.images ?? 0) / peak) * 100)}%`, ...heat((bucket.images ?? 0) / peak) }}
                >
                  {count}
                </span>
              </span>
              <span className="timeline-share" data-empty={share === null ? 'unknown' : 'share'} style={heat(share === null || high === low ? 1 : (share - low) / (high - low))}>
                {share === null ? '—' : formatNumber(Math.round(share))}
              </span>
              <span className="timeline-label">{hourOf(bucket.start)}</span>
            </button>
          );
        })}
      </div>
      <p className="timeline-key">
        <span>
          {t('receptionTimeline.keyImages', { peak: formatNumber(peak) })} <i />
        </span>
        {shares.length > 0 && (
          <span>
            {t('receptionTimeline.keyIntact', { low: formatNumber(low), high: formatNumber(high) })} <i />
          </span>
        )}
        <span>{t('receptionTimeline.keyHours')}</span>
      </p>
    </>
  );
}

/**
 * The last 24 hours, hour by hour (task 410, look of the approved mockup): the images received as bars and the share of the packets that
 * arrived under each. Selecting an hour zooms the charts of the page to it. Hours are UTC. An hour the station has no value for is a
 * dash, not zero images.
 */
export default function ReceptionTimelineWidget() {
  return <HistoryGate>{() => <Timeline />}</HistoryGate>;
}
