// SPDX-License-Identifier: GPL-3.0-or-later

import type { SeriesInfo } from '../../../api/metricsHistory';
import { useI18n } from '../../../i18n/useI18n';
import { countUnit, formatWithUnit, thresholdState, unitSymbol, valuesOf, wideIncreases } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { Sparkline } from '../../../shared/charts/Sparkline';
import { useDashboardLook } from '../../../shared/widgets/look';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import type { WidgetProps } from '../../../shared/widgets/types';
import { changeOf, digitsOf, keyFigure } from '../data/keyFigures';
import { PACKET_LOSS } from '../data/packetLoss';
import { useHistory, usePageData } from '../data/PageData';
import { FigureCards } from './FigureCards';
import { HistoryGate, type ReadyCatalogue } from './HistoryGate';
import { liveValueOf } from './liveValue';
import { splitUnit, useRangeText } from './NumberCardWidget';

/** The line of a figure has this many parts at most. */
const PARTS = 44;

function partMeans(values: readonly (number | null)[]): readonly (number | null)[] {
  const size = Math.ceil(values.length / PARTS);
  if (size <= 1) return values;
  return Array.from({ length: Math.ceil(values.length / size) }, (_, index) => {
    const present = values.slice(index * size, (index + 1) * size).filter((value): value is number => value !== null);
    return present.length === 0 ? null : present.reduce((sum, value) => sum + value, 0) / present.length;
  });
}

function KeyFigureCell({ name, info }: { readonly name: string; readonly info: SeriesInfo | undefined }) {
  const { t, formatNumber } = useI18n();
  const label = useSeriesLabel()(name);
  const rangeText = useRangeText();
  const range = usePageSettings().range ?? DEFAULT_PAGE_RANGE;
  const { monitor, zoom } = usePageData();
  // An hour before is always inside six hours, whatever the page shows.
  const day = useHistory(info === undefined ? [] : [name], '6h');
  const shown = useHistory(info === undefined ? [] : [name], range);

  const live = monitor.status === 'ready' ? liveValueOf(monitor.measurement(name)) : null;
  const figure = keyFigure(name, day.series, live);
  const counter = (info?.kind ?? 'gauge') === 'counter';
  const unit = info?.unit ?? (monitor.status === 'ready' ? (monitor.measurement(name)?.unit ?? '') : '');
  const digits = digitsOf(name);
  const write = (value: number): readonly [string, string] =>
    digits === null ? splitUnit(formatWithUnit(value, countUnit(info?.kind, unit), formatNumber), unit) : [formatNumber(value, { minimumFractionDigits: digits, maximumFractionDigits: digits }), counter ? '' : unitSymbol(unit)];
  const [number, symbol] = figure.value === null ? ['—', ''] : write(figure.value);
  const change = changeOf(name, figure);
  const state = thresholdState(counter ? null : figure.value, info?.thresholds ?? null);

  const history = shown.series.get(name);
  const points = (history?.points ?? []).filter(([time]) => zoom === null || (time >= zoom[0] && time <= zoom[1]));
  const values = counter ? wideIncreases(points, PARTS) : partMeans(valuesOf(points).values);
  const title = name === PACKET_LOSS ? t('mission.figure.lossNow') : name === 'pipeline.images_received' ? t('mission.figure.imagesHour') : counter ? t('mission.figure.lastHour', { name: label }) : label;
  return (
    <li className="key-figure" data-figure={name}>
      <h3 title={title}>{title}</h3>
      <p className="key-value" data-state={state === 'warning' || state === 'error' ? state : undefined}>
        {number}
        {symbol !== '' && <small> {symbol}</small>}
        {(state === 'warning' || state === 'error') && <span className="visually-hidden"> {t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}</span>}
      </p>
      <p className="key-change">
        {change === null ? (
          t(info === undefined ? 'mission.figure.notKept' : 'mission.figure.noChange')
        ) : (
          <>
            <span data-tone={change.tone ?? undefined}>
              {change.direction === 'steady' ? (
                t('mission.figure.steady')
              ) : (
                <>
                  <span aria-hidden="true">{change.direction === 'up' ? '▲ ' : '▼ '}</span>
                  <span className="visually-hidden">{t(change.direction === 'up' ? 'cards.delta.up' : 'cards.delta.down')} </span>
                  {write(change.amount)[0]}
                </>
              )}
            </span>{' '}
            {t('mission.figure.hourAgo')}
          </>
        )}
      </p>
      {values.some((value) => value !== null) && (
        <Sparkline
          values={values}
          label={t('cards.sparkline', { name: label, range: rangeText(range), min: formatWithUnit(history?.summary.min ?? null, unit, formatNumber), max: formatWithUnit(history?.summary.max ?? null, unit, formatNumber) })}
        />
      )}
    </li>
  );
}

function Figures({ names, catalogue }: { readonly names: readonly string[]; readonly catalogue: ReadyCatalogue }) {
  const { t } = useI18n();
  return names.length === 0 ? (
    <p className="key-none">{t('mission.figure.none')}</p>
  ) : (
    <ul className="key-figures">
      {names.map((name) => (
        <KeyFigureCell key={name} name={name} info={catalogue.byName.get(name)} />
      ))}
    </ul>
  );
}

/**
 * The key figures of style A (task 412, look of the approved mockup): each with its change against an hour before and its line over the
 * range, or over the zoom of the page. Which ones, and their order, are the options of the widget.
 */
export default function KeyFiguresWidget({ options }: WidgetProps) {
  const chosen = options['series'];
  const names = Array.isArray(chosen) ? [...new Set(chosen as readonly string[])] : [];
  const cards = useDashboardLook() === 'chain' && names.length > 0;
  return <HistoryGate>{(catalogue) => (cards ? <FigureCards names={names} catalogue={catalogue} /> : <Figures names={names} catalogue={catalogue} />)}</HistoryGate>;
}
