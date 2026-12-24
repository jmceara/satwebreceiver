// SPDX-License-Identifier: GPL-3.0-or-later

import type { SeriesHistory, SeriesInfo } from '../../../api/metricsHistory';
import { Badge } from '../../../components/Badge';
import { StaleMark } from '../../../components/Value';
import { useI18n } from '../../../i18n/useI18n';
import { Gauge } from '../../../shared/charts/Gauge';
import { formatWithUnit, thresholdState } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { usePageSettings } from '../../../shared/widgets/pageSettings';
import type { WidgetProps } from '../../../shared/widgets/types';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate } from './HistoryGate';
import { DEFAULT_RANGE, liveValueOf } from './NumberCardWidget';

/** A round number at or above `value`, for the end of a scale. */
export function niceCeil(value: number): number {
  if (!(value > 0)) return 1;
  const magnitude = 10 ** Math.floor(Math.log10(value));
  for (const step of [1, 2, 2.5, 5, 10]) if (step * magnitude >= value) return step * magnitude;
  return 10 * magnitude;
}

/**
 * The ends of the scale of a gauge, from facts the station gives: a percentage is 0 to 100; a measurement with thresholds
 * runs to a little past the highest one; any other uses the largest value of the range of the page. `null`: the scale is not known.
 */
export function scaleOf(info: SeriesInfo, answer: SeriesHistory | undefined, value: number | null): readonly [number, number] | null {
  if (info.unit === 'percent') return [0, 100];
  const top = Math.max(value ?? 0, answer?.summary.max ?? 0);
  if (info.thresholds !== null) {
    const high = Math.max(info.thresholds.warning, info.thresholds.error, top);
    const low = Math.min(0, info.thresholds.warning, info.thresholds.error, answer?.summary.min ?? 0);
    return [low, niceCeil(high * 1.15)];
  }
  if (answer?.summary.max === null || answer === undefined) return value === null ? null : [Math.min(0, value), niceCeil(Math.abs(value) * 1.5)];
  const low = Math.min(0, answer.summary.min ?? 0, value ?? 0);
  return top <= low ? null : [low, niceCeil(top * 1.1)];
}

function Body({ name, info }: { readonly name: string; readonly info: SeriesInfo | undefined }) {
  const { t, formatNumber } = useI18n();
  const label = useSeriesLabel()(name);
  const range = usePageSettings().range ?? DEFAULT_RANGE;
  const { monitor } = usePageData();
  const history = useHistory(info === undefined ? [] : [name], range);
  const answer = history.series.get(name);
  const live = monitor.status === 'ready' ? liveValueOf(monitor.measurement(name)) : null;
  const value = live ?? answer?.latest?.value ?? null;
  if (info === undefined) {
    return (
      <div className="gauge-widget">
        <p className="ncard-label">{label}</p>
        <p className="ncard-note">{t('cards.notKept')}</p>
      </div>
    );
  }
  const scale = scaleOf(info, answer, value);
  const state = thresholdState(value, info.thresholds);
  const text = formatWithUnit(value, info.unit, formatNumber);
  return (
    <div className="gauge-widget" data-state={state ?? 'none'}>
      <p className="ncard-label">{label}</p>
      {value === null ? (
        <p className="ncard-note">{t('gauge.noValue')}</p>
      ) : scale === null ? (
        <>
          <p className="ncard-value">
            <span className="ncard-number">{text}</span>
          </p>
          <p className="ncard-note">{t('gauge.noScale')}</p>
        </>
      ) : (
        <Gauge value={value} min={scale[0]} max={scale[1]} state={state} label={label} valueText={text} marks={info.thresholds === null ? [] : [info.thresholds.warning, info.thresholds.error]} />
      )}
      <p className="gauge-range">
        {scale === null ? null : t('gauge.scale', { min: formatWithUnit(scale[0], info.unit, formatNumber), max: formatWithUnit(scale[1], info.unit, formatNumber) })}
        {monitor.status === 'ready' && monitor.stale && <StaleMark />}
      </p>
      {info.thresholds !== null && (
        <p className="gauge-state">
          {state === 'warning' || state === 'error' ? (
            <Badge tone={state === 'error' ? 'error' : 'attention'}>{t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}</Badge>
          ) : state === 'ok' ? (
            <Badge tone="success">{t('gauge.normal')}</Badge>
          ) : null}{' '}
          {t('gauge.thresholds', { warning: formatWithUnit(info.thresholds.warning, info.unit, formatNumber), error: formatWithUnit(info.thresholds.error, info.unit, formatNumber) })}
        </p>
      )}
    </div>
  );
}

/** A gauge (task 409): one measurement on a half-circle scale taken from the station's own facts (percentage, thresholds, range). */
export default function GaugeWidget({ options }: WidgetProps) {
  const name = String(options['series'] ?? 'cpu.usage_percent');
  return <HistoryGate>{(catalogue) => <Body name={name} info={catalogue.byName.get(name)} />}</HistoryGate>;
}
