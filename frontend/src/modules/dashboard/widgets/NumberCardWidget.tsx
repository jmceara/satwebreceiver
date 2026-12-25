// SPDX-License-Identifier: GPL-3.0-or-later

import { type HistoryRange, type SeriesHistory, type SeriesInfo } from '../../../api/metricsHistory';
import { Badge } from '../../../components/Badge';
import { Button } from '../../../components/Button';
import { StaleMark } from '../../../components/Value';
import { useI18n } from '../../../i18n/useI18n';
import { wideIncreases, countUnit, deltaOf, formatPlain, formatSigned, formatWithUnit, thresholdState, valuesOf, type Delta } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { Sparkline } from '../../../shared/charts/Sparkline';
import { useDashboardLook } from '../../../shared/widgets/look';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import type { WidgetProps } from '../../../shared/widgets/types';
import { livePacketLoss, PACKET_LOSS } from '../data/packetLoss';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate } from './HistoryGate';
import { liveValueOf } from './liveValue';

export { liveValueOf };
export const DEFAULT_RANGE: HistoryRange = DEFAULT_PAGE_RANGE;

/** The range of a page as words for a sentence (`6 h`). */
export function useRangeText(): (range: HistoryRange) => string {
  const { t } = useI18n();
  return (range) =>
    t(
      (
        { '15m': 'charts.range.m15', '1h': 'charts.range.h1', '6h': 'charts.range.h6', '24h': 'charts.range.h24', '7d': 'charts.range.d7' } as const
      )[range],
    );
}

/** Steps of the sparkline of a counter. */
const SPARK_STEPS = 24;

/** The mean of each of at most `count` parts of the range: the line of style B is as calm as its mockup. */
const SPARK_MEANS = 32;
function means(values: readonly (number | null)[], count: number): readonly (number | null)[] {
  const size = Math.ceil(values.length / count);
  if (size <= 1) return values;
  return Array.from({ length: Math.ceil(values.length / size) }, (_, index) => {
    const present = values.slice(index * size, (index + 1) * size).filter((value): value is number => value !== null);
    return present.length === 0 ? null : present.reduce((sum, value) => sum + value, 0) / present.length;
  });
}

/** Measurements where more is better: only these colour their change, any other is written in the neutral colour. */
const MORE_IS_BETTER: ReadonlySet<string> = new Set(['pipeline.snr_db', 'pipeline.mer_db', 'pipeline.processing_ratio_percent', 'pipeline.signal_level_dbfs']);

/** Measurements where less is better, for the comparison of style B. */
const LESS_IS_BETTER: ReadonlySet<string> = new Set([
  PACKET_LOSS, 'pipeline.packets_lost', 'cpu.usage_percent', 'cpu.process_percent', 'memory.used_percent', 'memory.used_bytes', 'temperature.cpu_celsius', 'storage.volume0_used_percent',
  'reception.sample_loss', 'pipeline.channel_error_rate_percent', 'pipeline.vcdus_skipped', 'pipeline.rs_octets_corrected', 'pipeline.markers_with_errors',
]);

/** What a figure of style B is, under it; a counter says that it counts since the start. */
function useCardNote(): (name: string, counter: boolean) => string {
  const { t, formatNumber } = useI18n();
  const { monitor } = usePageData();
  const live = (name: string) => (monitor.status === 'ready' ? liveValueOf(monitor.measurement(name)) : null);
  const size = (value: number) => formatWithUnit(value, 'bytes', formatNumber);
  return (name, counter) => {
    switch (name) {
      case 'pipeline.snr_db':
        return t('gauge.estimate');
      case 'pipeline.processing_ratio_percent':
        return t('analytics.card.ratio');
      case 'temperature.cpu_celsius':
        return t('analytics.card.processor');
      case 'cpu.usage_percent': {
        const cores = monitor.status === 'ready' ? monitor.snapshot.measurements.filter((entry) => /^cpu\.core\d+_percent$/.test(entry.name)).length : 0;
        return cores > 0 ? t('analytics.card.cores', { count: cores }) : t('analytics.nowNote');
      }
      case 'memory.used_percent': {
        const [used, total] = [live('memory.used_bytes'), live('memory.total_bytes')];
        return used === null || total === null ? t('analytics.nowNote') : t('analytics.card.used', { used: size(used), total: size(total) });
      }
      case 'storage.volume0_used_percent': {
        const [free, total] = [live('storage.volume0_available_bytes'), live('storage.volume0_total_bytes')];
        return free === null || total === null ? t('analytics.nowNote') : t('analytics.card.free', { free: size(free), total: size(total) });
      }
      default:
        return t(counter || name === PACKET_LOSS ? 'analytics.sinceStart' : 'analytics.nowNote');
    }
  };
}

/** The mean of the range against the one of the period before it, or the increases of a counter in both (task 411). */
function PreviousLine({ name, history, unit, range }: { readonly name: string; readonly history: SeriesHistory; readonly unit: string; readonly range: string }) {
  const { t, formatNumber } = useI18n();
  const counter = history.kind === 'counter';
  const pick = (summary: SeriesHistory['summary'] | undefined) => (counter ? summary?.change : summary?.mean) ?? null;
  const [now, before] = [pick(history.summary), pick(history.previous?.summary)];
  if (now === null || before === null) return <p className="ncard-delta">{t('analytics.delta.noPrevious')}</p>;
  const amount = now - before;
  const text = unit === 'percent' ? t('analytics.delta.points', { amount: formatPlain(Math.abs(amount), formatNumber) }) : formatWithUnit(Math.abs(amount), countUnit(history.kind ?? undefined, unit), formatNumber);
  const against = t(counter ? 'analytics.delta.against' : 'analytics.delta.average', { range });
  if (!/[1-9]/.test(text)) {
    return (
      <p className="ncard-delta">
        <b>{t('analytics.delta.none')}</b> {against}
      </p>
    );
  }
  const good = MORE_IS_BETTER.has(name) || (counter && !LESS_IS_BETTER.has(name)) ? 1 : LESS_IS_BETTER.has(name) ? -1 : 0;
  return (
    <p className="ncard-delta" data-tone={good === 0 ? undefined : Math.sign(amount) === good ? 'good' : 'bad'}>
      <b>
        <span aria-hidden="true">{amount > 0 ? '▲ +' : '▼ −'}</span>
        <span className="visually-hidden">{t(amount > 0 ? 'cards.delta.up' : 'cards.delta.down')} </span>
        {text}
      </b>{' '}
      {against}
    </p>
  );
}

function DeltaLine({ name, delta, unit, range }: { readonly name: string; readonly delta: Delta; readonly unit: string; readonly range: string }) {
  const { t, formatNumber } = useI18n();
  const text = formatWithUnit(Math.abs(delta.amount), unit, formatNumber);
  if (delta.amount === 0 || !/[1-9]/.test(text)) return <p className="ncard-delta">{t('cards.delta.none', { range })}</p>;
  if (delta.kind === 'increase') return <p className="ncard-delta">{t('cards.delta.increase', { amount: formatSigned(delta.amount, unit, formatNumber), range })}</p>;
  const up = delta.amount > 0;
  return (
    <p className="ncard-delta" data-tone={!MORE_IS_BETTER.has(name) ? undefined : up ? 'good' : 'bad'}>
      <span aria-hidden="true">{up ? '▲' : '▼'}</span> <span className="visually-hidden">{t(up ? 'cards.delta.up' : 'cards.delta.down')}</span> {t('cards.delta.change', { amount: text, range })}
    </p>
  );
}

/** The number and its unit apart, so the unit is drawn smaller; a duration stays whole. */
export function splitUnit(text: string, unit: string): readonly [string, string] {
  const at = text.lastIndexOf(' ');
  return at < 0 || unit === 's' ? [text, ''] : [text.slice(0, at), text.slice(at + 1)];
}

function Card({ name, info }: { readonly name: string; readonly info: SeriesInfo | undefined }) {
  const { t, formatNumber } = useI18n();
  const label = useSeriesLabel()(name);
  const rangeText = useRangeText();
  const analytics = useDashboardLook() === 'analytics';
  const noteOf = useCardNote();
  const range = usePageSettings().range ?? DEFAULT_RANGE;
  const { monitor } = usePageData();
  const history = useHistory(info === undefined ? [] : [name], range);
  const answer: SeriesHistory | undefined = history.series.get(name);

  const live = monitor.status !== 'ready' ? null : name === PACKET_LOSS ? livePacketLoss(monitor.measurement) : liveValueOf(monitor.measurement(name));
  const unit = info?.unit ?? (monitor.status === 'ready' ? (monitor.measurement(name)?.unit ?? '') : '');
  const thresholds = info?.thresholds ?? (monitor.status === 'ready' ? (monitor.measurement(name)?.thresholds ?? null) : null);
  const value = live ?? answer?.latest?.value ?? null;
  const state = thresholdState(value, thresholds);
  const stale = monitor.status === 'ready' && monitor.stale;

  const values = answer === undefined ? null : answer.kind === 'counter' ? wideIncreases(answer.points, SPARK_STEPS) : analytics ? means(valuesOf(answer.points).values, SPARK_MEANS) : valuesOf(answer.points).values;
  const hasLine = values !== null && values.some((entry) => entry !== null);
  // The change from the start of the range: the previous period is in the charts (*Compare*).
  const delta = answer === undefined ? null : deltaOf({ ...answer, previous: null });

  if (value === null && info === undefined) {
    return (
      <div className="ncard" data-state="none">
        <p className="ncard-note">{t('cards.notKept')}</p>
      </div>
    );
  }
  const kind = answer?.kind ?? undefined;
  const [number, symbol] = splitUnit(formatWithUnit(value, countUnit(kind, unit), formatNumber), unit);
  return (
    <div className="ncard" data-state={state ?? 'none'}>
      <p className="ncard-value">
        <span className="ncard-number">
          {number}
          {symbol !== '' && <small> {symbol}</small>}
        </span>
        {stale && <StaleMark />}
        {(state === 'warning' || state === 'error') && <Badge tone={state === 'error' ? 'error' : 'attention'}>{t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}</Badge>}
      </p>
      {analytics && <p className="ncard-sub">{noteOf(name, (info?.kind ?? kind) === 'counter')}</p>}
      {hasLine ? (
        <>
          {!analytics && delta !== null && <DeltaLine name={name} delta={delta} unit={unit === 'bytes' || unit === 's' ? unit : 'count'} range={rangeText(range)} />}
          <Sparkline
            values={values}
            tone={state === 'warning' || state === 'error' ? state : undefined}
            label={t('cards.sparkline', { name: label, range: rangeText(range), min: formatWithUnit(answer?.summary.min ?? null, unit, formatNumber), max: formatWithUnit(answer?.summary.max ?? null, unit, formatNumber) })}
          />
          {analytics && answer !== undefined && <PreviousLine name={name} history={answer} unit={unit} range={rangeText(range)} />}
        </>
      ) : (
        <p className="ncard-note">{history.status === 'loading' || history.status === 'idle' ? t('cards.loading') : history.status === 'error' ? t('cards.historyError') : t('cards.noHistory')}</p>
      )}
      {history.status === 'error' && (
        <Button size="small" onClick={history.retry}>
          {t('widgets.state.retry')}
        </Button>
      )}
      {!analytics && info?.provenance === 'estimate' && <WidgetHead place="suffix">({t('gauge.estimate')})</WidgetHead>}
      {info?.provenance !== undefined && info.provenance !== 'measured' && <p className="visually-hidden">{t(`cards.provenance.${info.provenance === 'calculated' ? 'calculated' : info.provenance === 'estimate' ? 'estimate' : 'other'}`)}</p>}
    </div>
  );
}

/**
 * A number card (task 409): the value of a measurement with its unit, the change from the start of the range of the page and a
 * sparkline over it. The box names the measurement. Real points only; a measurement the station keeps no history of is
 * said so; a colour appears only where the monitor defines a threshold.
 */
export default function NumberCardWidget({ options }: WidgetProps) {
  const name = String(options['series'] ?? 'pipeline.mer_db');
  return <HistoryGate>{(catalogue) => <Card name={name} info={catalogue.byName.get(name)} />}</HistoryGate>;
}
