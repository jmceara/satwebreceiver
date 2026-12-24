// SPDX-License-Identifier: GPL-3.0-or-later

import { type HistoryRange, type SeriesHistory, type SeriesInfo } from '../../../api/metricsHistory';
import type { Measurement } from '../../../api/types';
import { Badge } from '../../../components/Badge';
import { Button } from '../../../components/Button';
import { StaleMark } from '../../../components/Value';
import { useI18n } from '../../../i18n/useI18n';
import { wideIncreases, countUnit, deltaOf, formatSigned, formatWithUnit, thresholdState, valuesOf, type Delta } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { Sparkline } from '../../../shared/charts/Sparkline';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import type { WidgetProps } from '../../../shared/widgets/types';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate } from './HistoryGate';

export const DEFAULT_RANGE: HistoryRange = DEFAULT_PAGE_RANGE;

/** The live value of a measurement: a number the monitor really measured, else `null`. */
export function liveValueOf(measurement: Measurement | undefined): number | null {
  if (measurement === undefined || measurement.provenance === 'unavailable') return null;
  return typeof measurement.value === 'number' ? measurement.value : null;
}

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

/** Measurements where more is better: only these colour their change, any other is written in the neutral colour. */
const MORE_IS_BETTER: ReadonlySet<string> = new Set(['pipeline.snr_db', 'pipeline.mer_db', 'pipeline.processing_ratio_percent', 'pipeline.signal_level_dbfs']);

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
  const range = usePageSettings().range ?? DEFAULT_RANGE;
  const { monitor } = usePageData();
  const history = useHistory(info === undefined ? [] : [name], range);
  const answer: SeriesHistory | undefined = history.series.get(name);

  const live = monitor.status === 'ready' ? liveValueOf(monitor.measurement(name)) : null;
  const unit = info?.unit ?? (monitor.status === 'ready' ? (monitor.measurement(name)?.unit ?? '') : '');
  const thresholds = info?.thresholds ?? (monitor.status === 'ready' ? (monitor.measurement(name)?.thresholds ?? null) : null);
  const value = live ?? answer?.latest?.value ?? null;
  const state = thresholdState(value, thresholds);
  const stale = monitor.status === 'ready' && monitor.stale;

  const values = answer === undefined ? null : answer.kind === 'counter' ? wideIncreases(answer.points, SPARK_STEPS) : valuesOf(answer.points).values;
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
      {hasLine ? (
        <>
          {delta !== null && <DeltaLine name={name} delta={delta} unit={unit === 'bytes' || unit === 's' ? unit : 'count'} range={rangeText(range)} />}
          <Sparkline
            values={values}
            tone={state === 'warning' || state === 'error' ? state : undefined}
            label={t('cards.sparkline', { name: label, range: rangeText(range), min: formatWithUnit(answer?.summary.min ?? null, unit, formatNumber), max: formatWithUnit(answer?.summary.max ?? null, unit, formatNumber) })}
          />
        </>
      ) : (
        <p className="ncard-note">{history.status === 'loading' || history.status === 'idle' ? t('cards.loading') : history.status === 'error' ? t('cards.historyError') : t('cards.noHistory')}</p>
      )}
      {history.status === 'error' && (
        <Button size="small" onClick={history.retry}>
          {t('widgets.state.retry')}
        </Button>
      )}
      {info?.provenance === 'estimate' && <WidgetHead place="suffix">({t('gauge.estimate')})</WidgetHead>}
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
