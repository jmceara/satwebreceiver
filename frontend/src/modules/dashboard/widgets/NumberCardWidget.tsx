// SPDX-License-Identifier: GPL-3.0-or-later

import { type HistoryRange, type SeriesHistory, type SeriesInfo } from '../../../api/metricsHistory';
import type { Measurement } from '../../../api/types';
import { Badge } from '../../../components/Badge';
import { Button } from '../../../components/Button';
import { StaleMark } from '../../../components/Value';
import { useI18n } from '../../../i18n/useI18n';
import { counterIncreases, deltaOf, formatSigned, formatWithUnit, thresholdState, valuesOf, type Delta } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { Sparkline } from '../../../shared/charts/Sparkline';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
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

function deltaText(delta: Delta, unit: string, range: string, formatNumber: (value: number, options?: Intl.NumberFormatOptions) => string, t: ReturnType<typeof useI18n>['t']): string {
  const amount = formatSigned(delta.amount, unit, formatNumber);
  switch (delta.kind) {
    case 'increase':
      return t('cards.delta.increase', { amount, range });
    case 'againstPrevious':
      return t('cards.delta.previous', { amount, range });
    case 'change':
      return t('cards.delta.change', { amount, range });
  }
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

  const values = answer === undefined ? null : answer.kind === 'counter' ? counterIncreases(answer.points).values : valuesOf(answer.points).values;
  const hasLine = values !== null && values.some((entry) => entry !== null);
  const delta = answer === undefined ? null : deltaOf(answer);

  if (value === null && info === undefined) {
    return (
      <div className="ncard" data-state="none">
        <p className="ncard-label">{label}</p>
        <p className="ncard-note">{t('cards.notKept')}</p>
      </div>
    );
  }
  return (
    <div className="ncard" data-state={state ?? 'none'}>
      <p className="ncard-label">{label}</p>
      <p className="ncard-value">
        <span className="ncard-number">{formatWithUnit(value, unit, formatNumber)}</span>
        {stale && <StaleMark />}
        {(state === 'warning' || state === 'error') && <Badge tone={state === 'error' ? 'error' : 'attention'}>{t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}</Badge>}
      </p>
      {hasLine ? (
        <Sparkline
          values={values}
          tone={state === 'warning' || state === 'error' ? state : undefined}
          label={t('cards.sparkline', { name: label, range: rangeText(range), min: formatWithUnit(answer?.summary.min ?? null, unit, formatNumber), max: formatWithUnit(answer?.summary.max ?? null, unit, formatNumber) })}
        />
      ) : (
        <p className="ncard-note">{history.status === 'loading' || history.status === 'idle' ? t('cards.loading') : history.status === 'error' ? t('cards.historyError') : t('cards.noHistory')}</p>
      )}
      {delta !== null && hasLine && <p className="ncard-delta">{deltaText(delta, unit, rangeText(range), formatNumber, t)}</p>}
      {history.status === 'error' && (
        <Button size="small" onClick={history.retry}>
          {t('widgets.state.retry')}
        </Button>
      )}
      {info?.provenance !== undefined && info.provenance !== 'measured' && <p className="ncard-note">{t(`cards.provenance.${info.provenance === 'calculated' ? 'calculated' : info.provenance === 'estimate' ? 'estimate' : 'other'}`)}</p>}
    </div>
  );
}

/**
 * A number card (task 409): the value of a measurement with its unit, a sparkline over the range of the page and the change
 * against the start of the range or the previous period. Real points only; a measurement the station keeps no history of is
 * said so; a colour appears only where the monitor defines a threshold.
 */
export default function NumberCardWidget({ options }: WidgetProps) {
  const name = String(options['series'] ?? 'pipeline.mer_db');
  return <HistoryGate>{(catalogue) => <Card name={name} info={catalogue.byName.get(name)} />}</HistoryGate>;
}
