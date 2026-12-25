// SPDX-License-Identifier: GPL-3.0-or-later

import { RotateCcw, SlidersHorizontal, ZoomIn, ZoomOut, type LucideIcon } from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';

import { HISTORY_RANGES, type HistoryRange } from '../../api/metricsHistory';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { Switch } from '../../components/Switch';
import { formatUtc, TimeSeriesChart } from '../../components/TimeSeriesChart';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { WidgetHead } from '../widgets/headSlots';
import { ChartAreaIcon, ChartBarsIcon, ChartLineIcon, ChartTableIcon } from './chartIcons';
import { factsOf, hasValues, stackedOf, type ChartModel, type ChartRow } from './chartModel';
import { formatPlain, formatWithUnit } from './historyModel';
import type { PlotPane } from './missionPanes';
import { usePlotPinch } from './usePlotPinch';

export type ChartView = 'line' | 'area' | 'bars' | 'table';
export const CHART_VIEWS: readonly ChartView[] = ['line', 'area', 'bars', 'table'];
export type ZoomWindow = readonly [number, number];

const RANGE_LABELS: Readonly<Record<HistoryRange, TranslationKey>> = {
  '15m': 'charts.range.m15',
  '1h': 'charts.range.h1',
  '6h': 'charts.range.h6',
  '24h': 'charts.range.h24',
  '7d': 'charts.range.d7',
};

const VIEW_LABELS: Readonly<Record<ChartView, TranslationKey>> = {
  line: 'charts.view.line',
  area: 'charts.view.area',
  bars: 'charts.view.bars',
  table: 'charts.view.table',
};

const VIEW_ICONS: Readonly<Record<ChartView, LucideIcon>> = { line: ChartLineIcon, area: ChartAreaIcon, bars: ChartBarsIcon, table: ChartTableIcon };

/** Pixels of the plot when the box has no height of its own (and in a test without layout). */
const MIN_PLOT_HEIGHT = 140;
const DEFAULT_PLOT_HEIGHT = 200;

function useBoxHeight(): readonly [React.RefObject<HTMLDivElement | null>, number] {
  const box = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(0);
  useEffect(() => {
    const element = box.current;
    if (element === null || typeof ResizeObserver === 'undefined') return undefined;
    let frame = 0;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        setHeight(Math.round(element.clientHeight));
      });
    });
    observer.observe(element);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, []);
  return [box, height];
}

export interface HistoryChartProps {
  /** Already translated name of the chart. */
  readonly title: string;
  readonly model: ChartModel;
  readonly range: HistoryRange;
  readonly onRange: (range: HistoryRange) => void;
  readonly view: ChartView;
  readonly onView: (view: ChartView) => void;
  readonly compare: boolean;
  /** The range has a previous period to compare with (not 7 days). */
  readonly canCompare: boolean;
  readonly onCompare: (compare: boolean) => void;
  readonly zoom: ZoomWindow | null;
  readonly onZoom: (zoom: ZoomWindow | null) => void;
  readonly onToggleSeries: (name: string) => void;
  readonly stepSeconds: number;
  /** Whether the range, the comparison and the zoom are open; the owner keeps it, so it stays open while a new range loads. */
  readonly moreOpen: boolean;
  readonly onMoreOpen: (open: boolean) => void;
  /** Already translated: what the numbers are, beside the title (`dB`, `per min`); empty for none. */
  readonly unitText?: string;
  /** Style B (task 411): what the figures are under the title, a legend without boxes, solid bars and an axis that follows the values. */
  readonly analytics?: {
    readonly subtitle: string;
    readonly views: readonly ChartView[];
    /** The series stand on each other in the area and bars views. */
    readonly stacked: boolean;
    /** Written before the figure of a chart of one series, with the figure itself when it is not the last value. */
    readonly single: string;
    readonly figure?: string;
    /** Written after the figure (`/min`). */
    readonly after?: string;
  };
  /** Style A (task 412): what the figures are under the title, and one plot or two over the same times. */
  readonly mission?: {
    readonly subtitle: string;
    readonly panes: readonly PlotPane[];
    /** Written over a plot: its unit, or the name of its only series. */
    readonly paneText: (pane: PlotPane, of: number) => string;
    /** Written after the figure of a counter (`/min`). */
    readonly after: string;
    /** When the station started, Unix seconds. */
    readonly started: number | null;
  };
  /** Style C (task 414): what the chart shows is chosen in its header, the types are words, and the overview stands under the plot. */
  readonly chain?: { readonly chooser: ReactNode; readonly under: ReactNode };
  /** The history is being read again (a new range). */
  readonly loading: boolean;
}

function RangeButtons({ range, onRange }: Pick<HistoryChartProps, 'range' | 'onRange'>) {
  const { t } = useI18n();
  return (
    <div className="hchart-ranges" role="group" aria-label={t('charts.range.label')}>
      {HISTORY_RANGES.map((value) => (
        <button
          key={value}
          type="button"
          className="hchart-range"
          aria-pressed={range === value}
          onClick={() => {
            onRange(value);
          }}
        >
          {t(RANGE_LABELS[value])}
        </button>
      ))}
    </div>
  );
}

function ChartTable({ title, model, zoom }: { readonly title: string; readonly model: ChartModel; readonly zoom: ZoomWindow | null }) {
  const { t, formatNumber } = useI18n();
  const rows = model.rows.filter((row) => !row.hidden);
  const indexes = model.times.map((_, index) => index).filter((index) => {
    const time = model.times[index] ?? 0;
    return zoom === null || (time >= zoom[0] && time <= zoom[1]);
  });
  return (
    <div className="hchart-table" role="region" aria-label={t('charts.table.region', { title })} tabIndex={0}>
      <table>
        <caption className="visually-hidden">{t('charts.table.caption', { title })}</caption>
        <thead>
          <tr>
            <th scope="col">{t('charts.table.time')}</th>
            {rows.map((row) => (
              <th key={row.key} scope="col">
                {row.label}
                {row.unit === '' ? '' : ` (${row.unit})`}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {[...indexes].reverse().map((index) => (
            <tr key={model.times[index]}>
              <th scope="row">{formatUtc(model.times[index])}</th>
              {rows.map((row) => {
                const value = row.values[index] ?? null;
                return <td key={row.key}>{value === null ? '—' : formatPlain(value, formatNumber)}</td>;
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function lastOf(values: readonly (number | null)[]): number | null {
  for (let index = values.length - 1; index >= 0; index -= 1) {
    const value = values[index];
    if (value !== null && value !== undefined) return value;
  }
  return null;
}

function Legend({
  rows,
  units,
  index,
  onToggle,
  analytics,
  after = '',
  previousLabel,
}: {
  readonly after?: string | undefined;
  readonly rows: readonly ChartRow[];
  readonly analytics: HistoryChartProps['analytics'];
  readonly previousLabel: string;
  /** Each value with its unit; false when the unit is written once beside the title. */
  readonly units: boolean;
  readonly index: number | null;
  readonly onToggle: (name: string) => void;
}) {
  const { t, formatNumber } = useI18n();
  if (analytics !== undefined) {
    const own = rows.filter((row) => !row.previous);
    const only = own.length === 1 ? own[0] : undefined;
    if (only !== undefined) {
      const value = index === null ? lastOf(only.values) : (only.values[index] ?? null);
      return (
        <p className="hchart-legend hchart-single">
          <span className="hchart-swatch" style={{ ['--swatch' as string]: `var(${only.color})` }} aria-hidden="true" />
          {index === null ? analytics.single : only.label} <span className="hchart-legend-value">{index === null && analytics.figure !== undefined ? analytics.figure : formatWithUnit(value, only.unit, formatNumber)}{analytics.after}</span>
          {rows.length > own.length && (
            <>
              <span className="hchart-swatch hchart-previous" data-dash="true" aria-hidden="true" />
              {previousLabel}
            </>
          )}
        </p>
      );
    }
  }
  return (
    <ul className="hchart-legend" aria-label={t('charts.legend.label')}>
      {rows.filter((row) => analytics === undefined || !row.previous).map((row) => {
        const value = index === null ? lastOf(row.values) : (row.values[index] ?? null);
        return (
          <li key={row.key}>
            <button
              type="button"
              className="hchart-legend-item"
              aria-pressed={!row.hidden}
              title={t('charts.legend.toggle', { name: row.label })}
              onClick={() => {
                onToggle(row.name);
              }}
            >
              <span className="hchart-swatch" data-dash={row.previous || (row.pattern === 'dashed' && analytics?.stacked !== true)} data-dots={(row.pattern === 'dotted' && analytics?.stacked !== true) || undefined} style={{ ['--swatch' as string]: `var(${row.color})` }} aria-hidden="true" />
              <span className="hchart-legend-label">{row.label}</span>
              <span className="hchart-legend-value">
                {formatWithUnit(value, units ? row.unit : 'count', formatNumber)}
                {row.counter && value !== null && after}
              </span>
            </button>
          </li>
        );
      })}
      {analytics !== undefined && rows.some((row) => row.previous) && (
        <li className="hchart-previous-note">
          <span className="hchart-swatch hchart-previous" data-dash="true" aria-hidden="true" />
          {previousLabel}
        </li>
      )}
    </ul>
  );
}

/** The values under the pointer. The text for assistive technology is the read-out of the keyboard cursor and the table. */
function Tooltip({ model, index, left }: { readonly model: ChartModel; readonly index: number; readonly left: number }) {
  const { formatNumber } = useI18n();
  const time = model.times[index];
  if (time === undefined) return null;
  return (
    <div className="hchart-tip" aria-hidden="true" style={left > 260 ? { right: `calc(100% - ${String(Math.round(left - 14))}px)` } : { left: `${String(Math.round(left + 14))}px` }}>
      <strong>{`${new Date(time * 1000).toISOString().slice(11, 16)} UTC`}</strong>
      {model.rows
        .filter((row) => !row.hidden)
        .map((row) => (
          <span key={row.key}>
            <i className="hchart-swatch" data-dash={row.previous} style={{ ['--swatch' as string]: `var(${row.color})` }} />
            {row.label}
            <b>{formatWithUnit(row.values[index] ?? null, row.unit, formatNumber)}</b>
          </span>
        ))}
    </div>
  );
}

/** Style A: the height of a plot under its line of text; the first of two is the taller one, and the last one has the times. */
const PANE_TEXT = 20;
const TIMES_HEIGHT = 24;
export function paneHeight(height: number, at: number, count: number): number {
  const room = height - TIMES_HEIGHT - count * PANE_TEXT;
  const share = count === 1 ? 1 : at === 0 ? 1 / (1 + 0.75 * (count - 1)) : 0.75 / (1 + 0.75 * (count - 1));
  return Math.max(48, Math.floor(room * share)) + (at === count - 1 ? TIMES_HEIGHT : 0);
}

/**
 * The large time-series chart with its controls (task 409): type and legend in view; the range of this chart alone, the
 * comparison with the previous period and the zoom (buttons and a two-handle window that works by touch and keyboard; dragging
 * on the plot zooms too) behind *More chart controls*; a table of the same values and a text summary. It draws what `model` holds: real points, gaps as gaps.
 */
export function HistoryChart(props: HistoryChartProps) {
  const { title, model, range, view, compare, canCompare, zoom, stepSeconds, loading } = props;
  const { t, formatNumber } = useI18n();
  const [box, boxHeight] = useBoxHeight();
  const { moreOpen } = props;
  const [hover, setHover] = useState<{ readonly index: number; readonly left: number; readonly own: boolean } | null>(null);
  const [keyboard, setKeyboard] = useState<number | null>(null);
  const summaryId = useId();
  const moreId = useId();
  const readoutId = useId();

  const first = model.times[0];
  const last = model.times.at(-1);
  const bounds: ZoomWindow | null = first === undefined || last === undefined || last <= first ? null : [first, last];
  const shown = zoom ?? bounds;
  const data = hasValues(model);

  // The first and the last point of the range change with each answer: a stale cursor or zoom is dropped.
  const resetKey = `${range}:${String(model.times.length)}`;
  const [seenKey, setSeenKey] = useState(resetKey);
  if (seenKey !== resetKey) {
    setSeenKey(resetKey);
    setKeyboard(null);
  }

  const chartSeries = useMemo(() => model.series.map((entry) => ({ ...entry, kind: view === 'area' || view === 'bars' ? view : ('line' as const) })), [model.series, view]);
  const { analytics, mission } = props;
  const started = mission?.started ?? null;
  const markers = useMemo(() => (started === null ? undefined : [started]), [started]);
  const { chain } = props;
  const views = analytics?.views ?? CHART_VIEWS;
  const isAnalytics = analytics !== undefined;
  const stacked = analytics?.stacked === true && (view === 'area' || view === 'bars');
  const plot = useMemo(() => {
    if (!stacked) return { series: chartSeries, data: model.data };
    const stack = stackedOf({ ...model, series: chartSeries.map((entry) => (entry.dash === true ? { ...entry, kind: 'line' as const } : entry)) });
    // Solid bars are drawn the tallest first, so the lower ones stay in view.
    return view === 'bars' ? { series: [...stack.series].reverse(), data: [stack.data[0] ?? [], ...stack.data.slice(1).reverse()] } : stack;
  }, [stacked, chartSeries, model, view]);
  const yRange = useMemo<readonly [number | null, number | null] | undefined>(() => (model.percentOnly && !isAnalytics ? [0, 100] : undefined), [model.percentOnly, isAnalytics]);
  const facts = factsOf(model.rows);
  const summary = facts
    .map((fact) =>
      t('charts.summary.series', {
        label: fact.label,
        latest: formatWithUnit(fact.latest, fact.unit, formatNumber),
        min: formatWithUnit(fact.min, fact.unit, formatNumber),
        mean: formatWithUnit(fact.mean, fact.unit, formatNumber),
        max: formatWithUnit(fact.max, fact.unit, formatNumber),
      }),
    )
    .join(' ');

  const activeIndex = keyboard ?? hover?.index ?? null;
  const readout =
    keyboard === null || model.times[keyboard] === undefined
      ? ''
      : t('charts.cursor', {
          time: formatUtc(model.times[keyboard]),
          values: model.rows
            .filter((row) => !row.hidden)
            .map((row) => `${row.label}: ${formatWithUnit(row.values[keyboard] ?? null, row.unit, formatNumber)}`)
            .join(', '),
        });

  function setWindow(from: number, to: number) {
    if (bounds === null) return;
    const lo = Math.max(bounds[0], Math.min(from, to));
    const hi = Math.min(bounds[1], Math.max(from, to));
    if (hi - lo < Math.max(1, stepSeconds)) return;
    if (lo <= bounds[0] && hi >= bounds[1]) props.onZoom(null);
    else props.onZoom([lo, hi]);
  }

  const plotRef = useRef<HTMLDivElement>(null);
  usePlotPinch(plotRef, shown, setWindow, data && view !== 'table');

  function zoomBy(factor: number) {
    if (shown === null) return;
    const middle = (shown[0] + shown[1]) / 2;
    const half = ((shown[1] - shown[0]) / 2) * factor;
    setWindow(middle - half, middle + half);
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const count = model.times.length;
    if (count === 0) return;
    const current = keyboard ?? count;
    if (event.key === 'ArrowLeft') setKeyboard(Math.max(0, current - 1));
    else if (event.key === 'ArrowRight') setKeyboard(Math.min(count - 1, current === count ? count - 1 : current + 1));
    else if (event.key === 'Home') setKeyboard(0);
    else if (event.key === 'End') setKeyboard(count - 1);
    else if (event.key === 'Escape' && keyboard !== null) setKeyboard(null);
    else if (event.key === '+' || event.key === '=') zoomBy(0.5);
    else if (event.key === '-') zoomBy(2);
    else return;
    event.preventDefault();
  }

  const height = boxHeight > 0 ? Math.max(MIN_PLOT_HEIGHT, boxHeight) : DEFAULT_PLOT_HEIGHT;

  return (
    <div className="hchart">
      {(mission?.subtitle ?? analytics?.subtitle ?? props.unitText ?? '') !== '' && <WidgetHead place="suffix">{mission?.subtitle ?? analytics?.subtitle ?? props.unitText}</WidgetHead>}
      <WidgetHead place="extras">
        {chain?.chooser}
        <div className={chain === undefined ? 'hchart-types' : 'chain-segment'} role="group" aria-label={t('charts.view.label')}>
          {views.map((value) => (
            <button
              key={value}
              type="button"
              aria-pressed={view === value}
              aria-label={t(VIEW_LABELS[value])}
              title={t(VIEW_LABELS[value])}
              onClick={() => {
                // A second press on the view shown opens the range, the comparison and the zoom: the way for a finger.
                if (view === value && chain === undefined) props.onMoreOpen(!moreOpen);
                else props.onView(value);
              }}
            >
              {chain === undefined || value === 'table' ? <Icon icon={VIEW_ICONS[value]} /> : t(VIEW_LABELS[value])}
            </button>
          ))}
        </div>
        {chain === undefined && <button
          type="button"
          className="hchart-more"
          aria-label={t('charts.more')}
          title={t('charts.more')}
          aria-expanded={moreOpen}
          aria-controls={moreId}
          onClick={() => {
            props.onMoreOpen(!moreOpen);
          }}
        >
          <Icon icon={SlidersHorizontal} />
        </button>}
      </WidgetHead>
      <div id={moreId} className="hchart-zoom" hidden={!moreOpen}>
        {moreOpen && (
          <>
            <RangeButtons range={range} onRange={props.onRange} />
            <Switch
              label={t('charts.compare.label')}
              checked={compare && canCompare}
              disabled={!canCompare}
              help={canCompare ? undefined : t('charts.compare.unavailable')}
              onChange={(event) => {
                props.onCompare(event.target.checked);
              }}
            />
            {zoom !== null && (
              <Button
                size="small"
                onClick={() => {
                  props.onZoom(null);
                }}
              >
                <Icon icon={RotateCcw} />
                {t('charts.zoom.reset')}
              </Button>
            )}
          </>
        )}
        {moreOpen && bounds !== null && shown !== null && (
          <>
            <Button
              size="small"
              onClick={() => {
                zoomBy(0.5);
              }}
            >
              <Icon icon={ZoomIn} />
              {t('charts.zoom.in')}
            </Button>
            <Button
              size="small"
              onClick={() => {
                zoomBy(2);
              }}
            >
              <Icon icon={ZoomOut} />
              {t('charts.zoom.out')}
            </Button>
            <label className="hchart-slider">
              <span>{t('charts.zoom.from')}</span>
              <input
                type="range"
                min={bounds[0]}
                max={bounds[1]}
                step={Math.max(1, stepSeconds)}
                value={shown[0]}
                aria-valuetext={formatUtc(shown[0])}
                onChange={(event) => {
                  setWindow(Number(event.target.value), shown[1]);
                }}
              />
              <output>{formatUtc(shown[0])}</output>
            </label>
            <label className="hchart-slider">
              <span>{t('charts.zoom.to')}</span>
              <input
                type="range"
                min={bounds[0]}
                max={bounds[1]}
                step={Math.max(1, stepSeconds)}
                value={shown[1]}
                aria-valuetext={formatUtc(shown[1])}
                onChange={(event) => {
                  setWindow(shown[0], Number(event.target.value));
                }}
              />
              <output>{formatUtc(shown[1])}</output>
            </label>
            <p className="field-help">{t('charts.zoom.hint')}</p>
            {model.rows.some((row) => row.counter) && <p className="field-help">{t('charts.counterNote')}</p>}
          </>
        )}
      </div>
      {model.rows.length > 0 && data && <Legend rows={model.rows} analytics={analytics} after={mission?.after} previousLabel={t('charts.previous')} units={mission !== undefined || props.unitText === undefined || props.unitText === ''} index={view === 'table' ? null : activeIndex} onToggle={props.onToggleSeries} />}
      <div ref={box} className="hchart-plot" aria-busy={loading}>
        {!data ? (
          <p className="hchart-empty">{t('charts.noValues')}</p>
        ) : view === 'table' ? (
          <ChartTable title={title} model={model} zoom={zoom} />
        ) : (
          // The plot is a group that takes the arrow keys: the table view is the other way to read the same values.
          <div ref={plotRef} className="hchart-keys" tabIndex={0} role="group" aria-label={t('charts.keysLabel', { title })} aria-describedby={`${summaryId} ${readoutId}`} aria-keyshortcuts="ArrowLeft ArrowRight Home End + -" onKeyDown={onKeyDown}>
            {mission !== undefined ? (
              mission.panes.length === 0 ? (
                <p className="hchart-empty">{t('mission.allHidden')}</p>
              ) : (
                mission.panes.map((pane, at) => (
                  <div key={pane.names.join()} className="hchart-pane">
                    <p className="hchart-pane-text" aria-hidden="true">
                      {mission.paneText(pane, mission.panes.length)}
                    </p>
                    <TimeSeriesChart
                      series={pane.series}
                      data={pane.data}
                      fromZero={pane.fromZero}
                      hideTimes={at < mission.panes.length - 1}
                      height={paneHeight(height, at, mission.panes.length)}
                      label={mission.panes.length === 1 ? title : `${title}: ${pane.series.map((entry) => entry.label).join(', ')}`}
                      legend={false}
                      zoom={zoom}
                      onZoom={(window) => {
                        setWindow(window[0], window[1]);
                      }}
                      onCursor={(index, left, own) => {
                        setHover(index === null ? null : { index, left, own });
                      }}
                      look="mission"
                      syncKey="mission"
                      markers={markers}
                      markerText={t('mission.started')}
                      cursorIndex={keyboard}
                    />
                  </div>
                ))
              )
            ) : (
            <TimeSeriesChart
              series={plot.series}
              data={plot.data}
              stacked={stacked}
              height={height}
              yRange={yRange}
              label={title}
              legend={false}
              zoom={zoom}
              onZoom={(window) => {
                setWindow(window[0], window[1]);
              }}
              onCursor={(index, left) => {
                setHover(index === null ? null : { index, left, own: true });
              }}
              look={isAnalytics ? 'clean' : 'plain'}
              cursorIndex={keyboard}
            />
            )}
            {keyboard === null && hover?.own === true && <Tooltip model={model} index={hover.index} left={hover.left} />}
          </div>
        )}
      </div>
      {chain?.under}
      <p id={summaryId} className="visually-hidden">
        {summary === '' ? t('charts.noValues') : t('charts.summary.text', { title, summary })}
      </p>
      <p id={readoutId} className="visually-hidden" role="status" aria-live="polite">
        {readout}
      </p>
      {model.missing.length > 0 && <p className="hchart-note">{t('charts.missing', { names: model.missing.join(', ') })}</p>}
      {model.withoutAxis.length > 0 && <p className="hchart-note">{t('charts.withoutAxis', { names: model.withoutAxis.join(', ') })}</p>}
    </div>
  );
}
