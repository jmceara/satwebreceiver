// SPDX-License-Identifier: GPL-3.0-or-later

import uPlot from 'uplot';
import 'uplot/dist/uPlot.min.css';
import { useCallback, useEffect, useRef, useState } from 'react';

/**
 * How a series is drawn: a line, a stepped line (a state), a band (minimum to maximum around the mean), an area
 * (a line with the surface under it filled) or bars (task 409).
 */
export type ChartSeriesKind = 'line' | 'step' | 'band' | 'area' | 'bars';

export interface ChartSeries {
  /** Stable name of the series (the measurement it shows). */
  readonly name: string;
  /** Translated legend label. */
  readonly label: string;
  /** Unit symbol shown in the legend values; empty for none. */
  readonly unit: string;
  /** Name of a custom property of `tokens.css` (`--acc-info`): the colour follows the theme. */
  readonly color: string;
  readonly kind: ChartSeriesKind;
  /** Drawn dashed: the previous period of a comparison (task 409). Colour alone never tells two series apart. */
  readonly dash?: boolean | undefined;
  /** A line of its own pattern, so series are told apart without the colour (task 411). */
  readonly pattern?: 'dashed' | 'dotted' | undefined;
  /** Switched off by the legend: kept in the data, not drawn. */
  readonly hidden?: boolean | undefined;
  /** The vertical scale: `y` (default, left axis) or `y2` (right axis, for a second unit). */
  readonly scale?: 'y' | 'y2' | undefined;
}

/**
 * Values to draw: `data[0]` holds the times in seconds since the epoch; then one array per series in
 * the order of `series`, with `null` for a gap. A `band` series takes **three** arrays, in this order:
 * the mean (the line), the minimum and the maximum.
 */
export type ChartData = readonly (readonly (number | null)[])[];

interface TimeSeriesChartProps {
  readonly series: readonly ChartSeries[];
  readonly data: ChartData;
  /** Height of the plot in pixels. */
  readonly height?: number | undefined;
  /** Fixed ends of the vertical axis; `null` leaves that end to the data. */
  readonly yRange?: readonly [number | null, number | null] | undefined;
  /** Accessible name of the chart, already translated. */
  readonly label: string;
  /**
   * Instants marked by a dashed vertical line, seconds since the epoch (task 262: a receiver setting
   * change). The page lists them in text as well; the line alone carries no information.
   */
  readonly markers?: readonly number[] | undefined;
  /** The plot's own legend (live values below the plot); a page that draws its own legend turns it off. Default on. */
  readonly legend?: boolean | undefined;
  /** The window to show, seconds since the epoch (a zoom); `null` or absent shows all the data. */
  readonly zoom?: readonly [number, number] | null | undefined;
  /** Dragging a window on the plot asks for a zoom to it (the plot never zooms by itself, the page decides). */
  readonly onZoom?: ((window: readonly [number, number]) => void) | undefined;
  /** Index of the point the cursor is on, for a page that shows the values itself; `null` outside the plot. */
  readonly onCursor?: ((index: number | null, left: number) => void) | undefined;
  /**
   * `plain` is the look of the dashboard: horizontal grid lines only, times as HH:MM, thicker lines and a dot on the last value.
   * `clean` is `plain` without the dots and with solid bars (style B). Default: the framed look of the quality and monitor screens.
   */
  readonly look?: 'framed' | 'plain' | 'clean' | undefined;
  /** The series stand on each other: each column of `data` is already the sum up to it. */
  readonly stacked?: boolean | undefined;
  /** Puts the cursor on this index (keyboard); `null` takes it away. */
  readonly cursorIndex?: number | null | undefined;
}

/** A single point has no width: its axis shows a minute around it instead of years. */
function fitSinglePoint(plot: uPlot, data: ChartData): void {
  const times = data[0];
  const only = times?.length === 1 ? times[0] : null;
  if (only !== null && only !== undefined) plot.setScale('x', { min: only - SINGLE_POINT_PAD_S, max: only + SINGLE_POINT_PAD_S });
}

export const DEFAULT_CHART_HEIGHT = 180;
const FALLBACK_WIDTH = 320;
const FALLBACK_COLOR = '#808080';
const BAND_ALPHA = 0.18;
const STACK_ALPHA = 0.3;
const SINGLE_POINT_PAD_S = 30;

/** Colour of a token of the page now; the fallback applies where the style sheet is not loaded. */
export function readToken(token: string): string {
  const value = getComputedStyle(document.documentElement).getPropertyValue(token).trim();
  return value === '' ? FALLBACK_COLOR : value;
}

/** `#rrggbb` with an opacity; any other notation is returned as it is. */
export function withAlpha(color: string, alpha: number): string {
  const match = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(color);
  if (match === null) return color;
  const [, red = '0', green = '0', blue = '0'] = match;
  return `rgba(${String(parseInt(red, 16))}, ${String(parseInt(green, 16))}, ${String(parseInt(blue, 16))}, ${String(alpha)})`;
}

/** The time of the legend: UTC with the zone written. */
export function formatUtc(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined) return '';
  return `${new Date(seconds * 1000).toISOString().slice(0, 19).replace('T', ' ')} UTC`;
}

interface BuildInput {
  readonly series: readonly ChartSeries[];
  readonly width: number;
  readonly height: number;
  readonly yRange: readonly [number | null, number | null] | undefined;
  /** Resolves a token to a colour. */
  readonly color: (token: string) => string;
  /** Instants to mark, seconds since the epoch. */
  readonly markers?: readonly number[] | undefined;
  readonly legend?: boolean | undefined;
  /** A window dragged on the plot (seconds since the epoch). */
  readonly onSelect?: ((window: readonly [number, number]) => void) | undefined;
  readonly onCursor?: ((index: number | null, left: number) => void) | undefined;
  readonly look?: 'framed' | 'plain' | 'clean' | undefined;
  readonly stacked?: boolean | undefined;
}

/** Draws a dashed vertical line at each marker inside the plotted range. */
function drawMarkers(plot: uPlot, markers: readonly number[], stroke: string): void {
  const { ctx, bbox } = plot;
  const min = plot.scales['x']?.min;
  const max = plot.scales['x']?.max;
  if (min === undefined || max === undefined) return;
  ctx.save();
  ctx.strokeStyle = stroke;
  ctx.lineWidth = Math.max(1, uPlot.pxRatio);
  ctx.setLineDash([4 * uPlot.pxRatio, 3 * uPlot.pxRatio]);
  for (const time of markers) {
    if (time < min || time > max) continue;
    const x = Math.round(plot.valToPos(time, 'x', true));
    ctx.beginPath();
    ctx.moveTo(x, bbox.top);
    ctx.lineTo(x, bbox.top + bbox.height);
    ctx.stroke();
  }
  ctx.restore();
}

const DAY_S = 86_400;
const PLAIN_FONT = '12px "JetBrains Mono", ui-monospace, Consolas, monospace';

/** The numbers of the axis in the language of the page (the browser may have another). */
function plainNumbers(splits: readonly number[]): string[] {
  const language = typeof document === 'undefined' ? '' : document.documentElement.lang;
  const format = new Intl.NumberFormat(language === '' ? 'en' : language, { maximumFractionDigits: 6 });
  return splits.map((value) => format.format(value));
}

/** The step of the grid: about four lines, at 1, 2, 2.5 or 5 times a power of ten. */
export function plainStep(low: number, high: number): number {
  const raw = (high - low) / 4;
  if (!(raw > 0) || !Number.isFinite(raw)) return 1;
  const power = 10 ** Math.floor(Math.log10(raw));
  return (([1, 2, 2.5, 5, 10].find((factor) => factor * power >= raw) ?? 10) * power);
}

function plainSplits(low: number, high: number): number[] {
  const step = plainStep(low, high);
  const splits: number[] = [];
  for (let at = Math.ceil(low / step); at * step <= high; at += 1) splits.push(Number((at * step).toPrecision(12)));
  return splits;
}

/** The values with 8 % of room; areas and bars stand on zero. */
export function plainRange(dataMin: number | null, dataMax: number | null, fromZero: boolean): [number, number] {
  let low = dataMin ?? 0;
  let high = dataMax ?? 1;
  if (fromZero) {
    low = Math.min(0, low);
    high = Math.max(0, high);
  }
  const room = (high === low ? 1 : high - low) * 0.08;
  return [low === 0 ? 0 : low - room, high === 0 && low < 0 ? 0 : high + room];
}

/** The axis of the `clean` look ends on a line of its grid. */
export function cleanRange(dataMin: number | null, dataMax: number | null, fromZero: boolean): [number, number] {
  let low = fromZero ? Math.min(0, dataMin ?? 0) : (dataMin ?? 0);
  let high = fromZero ? Math.max(0, dataMax ?? 1) : (dataMax ?? 1);
  if (high === low) high = low + (Number.isInteger(low) ? 1 : 0.05);
  // A value on a line stays on it: the division leaves a rest in the last digits.
  const tidy = (value: number) => Number(value.toPrecision(12));
  // A wider range may ask for a wider step, whose lines are others: once more, until the step stays.
  // Bounded: a value that is not a number would never settle.
  let step = 0;
  for (let turn = 0; turn < 5; turn += 1) {
    const next = plainStep(low, high);
    if (next === step) break;
    step = next;
    low = tidy(Math.floor(tidy(low / step)) * step);
    high = tidy(Math.ceil(tidy(high / step)) * step);
  }
  return [low, high];
}

/** Every number of an axis with the same decimals. */
function evenNumbers(splits: readonly number[]): string[] {
  const language = typeof document === 'undefined' ? '' : document.documentElement.lang;
  const digits = Math.max(0, ...splits.map((value) => (String(value).split('.')[1] ?? '').length));
  const format = new Intl.NumberFormat(language === '' ? 'en' : language, { minimumFractionDigits: Math.min(6, digits), maximumFractionDigits: Math.min(6, digits) });
  return splits.map((value) => format.format(value));
}

/** The room of the numbers beside the axis, from the longest one (a digit of the axis font is 7.2 px wide). */
function axisRoom(values: readonly string[] | null): number {
  return Math.ceil(Math.max(2, ...(values ?? []).map((value) => value.length)) * 7.4) + 10;
}

/** Whether a time stands far enough from both ends of the axis for its text to be whole. */
function fitsAxis(plot: uPlot, time: number): boolean {
  const width = plot.bbox.width / uPlot.pxRatio;
  const at = plot.valToPos(time, 'x');
  return at >= 8 && at <= width - 14;
}

/** `07:00`, or `24 Dec` in the language of the page when the ticks are days apart. */
export function plainTicks(splits: readonly number[], step: number): string[] {
  return splits.map((time) => {
    const date = new Date(time * 1000);
    if (step < DAY_S) return date.toISOString().slice(11, 16);
    const language = typeof document === 'undefined' ? '' : document.documentElement.lang;
    return new Intl.DateTimeFormat(language === '' ? 'en' : language, { day: 'numeric', month: 'short', timeZone: 'UTC' }).format(date);
  });
}

/** A dot on the last value of each drawn line, with a ring in the colour of the surface. */
function drawEnds(plot: uPlot, colors: readonly (string | null)[], ring: string): void {
  const { ctx } = plot;
  const times = plot.data[0];
  colors.forEach((color, index) => {
    const series = plot.series[index + 1];
    const values = plot.data[index + 1];
    if (color === null || series === undefined || series.show === false || values === undefined) return;
    for (let at = values.length - 1; at >= 0; at -= 1) {
      const value = values[at];
      const time = times[at];
      if (value === null || value === undefined || time === undefined) continue;
      const max = plot.scales['x']?.max;
      if (max !== undefined && time > max) continue;
      const x = plot.valToPos(time, 'x', true);
      const y = plot.valToPos(value, series.scale ?? 'y', true);
      ctx.save();
      ctx.beginPath();
      ctx.arc(x, y, 5 * uPlot.pxRatio, 0, 2 * Math.PI);
      ctx.fillStyle = ring;
      ctx.fill();
      ctx.beginPath();
      ctx.arc(x, y, 3.5 * uPlot.pxRatio, 0, 2 * Math.PI);
      ctx.fillStyle = color;
      ctx.fill();
      ctx.restore();
      break;
    }
  });
}

function legendValue(unit: string) {
  return (_plot: uPlot, value: number | null): string =>
    value === null ? '—' : `${String(Math.round(value * 1000) / 1000)}${unit === '' ? '' : ` ${unit}`}`;
}

/** The options of the plot, pure: the colours come in through `color`. */
export function buildOptions({ series, width, height, yRange, color, markers, legend = true, onSelect, onCursor, look = 'framed', stacked = false }: BuildInput): uPlot.Options {
  const clean = look === 'clean';
  const plain = look === 'plain' || clean;
  const axisText = color('--text-muted');
  const grid = color('--border');
  const drawn: uPlot.Series[] = [{ label: 'UTC', value: (_plot, value) => formatUtc(value) }];
  const bands: uPlot.Band[] = [];
  for (const entry of series) {
    const stroke = color(entry.color);
    const value = legendValue(entry.unit);
    const base: uPlot.Series = {
      label: entry.label,
      stroke,
      width: plain ? 2 : 1.5,
      value,
      spanGaps: false,
      points: { show: false },
      ...(entry.hidden === true ? { show: false } : {}),
      ...(entry.dash === true ? { dash: clean ? [4, 4] : [6, 4], ...(clean ? { width: 1.5 } : {}) } : entry.pattern === undefined || stacked ? {} : { dash: entry.pattern === 'dashed' ? [9, 3] : [2, 3] }),
      ...(entry.scale === 'y2' ? { scale: 'y2' } : {}),
    };
    if (entry.kind === 'area') {
      drawn.push({ ...base, fill: withAlpha(stroke, stacked ? STACK_ALPHA : BAND_ALPHA) });
    } else if (entry.kind === 'bars') {
      const bars = uPlot.paths.bars;
      drawn.push({ ...base, fill: clean ? stroke : withAlpha(stroke, 0.5), width: clean ? 0 : 1, ...(bars === undefined ? {} : { paths: bars(clean ? { size: [0.86, 40], radius: 0.2 } : { size: [0.8, 40] }) }) });
    } else if (entry.kind === 'step') {
      const stepped = uPlot.paths.stepped;
      drawn.push(stepped === undefined ? base : { ...base, paths: stepped({ align: 1 }) });
    } else if (entry.kind === 'band') {
      drawn.push(base);
      // Minimum and maximum: no line of their own, only the filled band between them.
      const edge: uPlot.Series = {
        stroke,
        width: 0,
        value,
        spanGaps: false,
        points: { show: false },
        ...(entry.hidden === true ? { show: false } : {}),
        ...(entry.scale === 'y2' ? { scale: 'y2' } : {}),
      };
      const low = drawn.length;
      drawn.push({ ...edge, label: `${entry.label} (min)` }, { ...edge, label: `${entry.label} (max)` });
      bands.push({ series: [low + 1, low], fill: withAlpha(stroke, BAND_ALPHA) });
    } else {
      drawn.push(base);
    }
  }
  if (stacked) {
    // The surface of each series ends where the drawn one under it begins.
    const areas = series.flatMap((entry, index) => (entry.kind === 'area' && entry.hidden !== true ? [index + 1] : []));
    areas.forEach((upper, position) => {
      const lower = areas[position - 1];
      if (lower !== undefined) bands.push({ series: [upper, lower] });
    });
  }
  const options: uPlot.Options = {
    width,
    height,
    series: drawn,
    bands,
    legend: legend ? { live: true } : { show: false },
    cursor: {
      drag: { x: onSelect !== undefined, y: false, setScale: false },
      points: { show: false },
    },
    tzDate: (seconds) => uPlot.tzDate(new Date(seconds * 1000), 'Etc/UTC'),
    scales: {
      x: { time: true },
      y: plain ? { range: (_plot, dataMin, dataMax) => (clean ? cleanRange : plainRange)(dataMin, dataMax, series.some((entry) => entry.kind === 'area' || entry.kind === 'bars')) } : {},
    },
    axes: plain
      ? [
          { stroke: axisText, font: PLAIN_FONT, grid: { show: false }, ticks: { show: false }, size: 24, space: 78, values: (plot, splits, _axis, _space, step) => plainTicks(splits, step).map((text, index) => (fitsAxis(plot, splits[index] ?? 0) ? text : '')) },
          { stroke: axisText, font: PLAIN_FONT, grid: { stroke: color('--border-soft'), width: 1 }, ticks: { show: false }, size: clean ? (_plot, values) => axisRoom(values) : 52, splits: (_plot, _axis, low, high) => plainSplits(low, high), values: (_plot, splits) => (clean ? evenNumbers(splits) : plainNumbers(splits)) },
        ]
      : [
          { stroke: axisText, grid: { stroke: grid, width: 1 }, ticks: { stroke: grid, width: 1 }, label: 'UTC', labelSize: 18, labelFont: '12px sans-serif' },
          { stroke: axisText, grid: { stroke: grid, width: 1 }, ticks: { stroke: grid, width: 1 }, size: 56 },
        ],
    ...(plain ? { padding: [10, 10, 0, 0] as [number, number, number, number] } : {}),
  };
  if (series.some((entry) => entry.scale === 'y2')) {
    options.scales = { ...options.scales, y2: {} };
    options.axes = [
      ...(options.axes ?? []),
      // uPlot declares `Side` as a const enum, which cannot be used with isolated modules: 1 is the right side.
      // eslint-disable-next-line @typescript-eslint/no-unsafe-enum-assignment
      { scale: 'y2', side: 1, stroke: axisText, grid: { show: false }, ticks: plain ? { show: false } : { stroke: grid, width: 1 }, size: plain ? 52 : 56, ...(plain ? { font: PLAIN_FONT } : {}) },
    ];
  }
  const hooks: uPlot.Hooks.Arrays = {};
  if (markers !== undefined && markers.length > 0) {
    const stroke = color('--acc-attention');
    hooks.draw = [
      (plot) => {
        drawMarkers(plot, markers, stroke);
      },
    ];
  }
  if (plain && !clean) {
    // A band takes three columns; the plain look draws lines, areas and bars, one column each.
    const ends = series.map((entry) => (entry.kind === 'bars' || entry.dash === true ? null : color(entry.color)));
    const ring = color('--surface');
    hooks.draw = [
      ...(hooks.draw ?? []),
      (plot) => {
        drawEnds(plot, ends, ring);
      },
    ];
  }
  if (onSelect !== undefined) {
    hooks.setSelect = [
      (plot) => {
        const { left, width } = plot.select;
        if (width < 4) return;
        const from = plot.posToVal(left, 'x');
        const to = plot.posToVal(left + width, 'x');
        plot.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
        if (Number.isFinite(from) && Number.isFinite(to) && to > from) onSelect([from, to]);
      },
    ];
  }
  if (onCursor !== undefined) {
    hooks.setCursor = [
      (plot) => {
        const { idx, left } = plot.cursor;
        const inside = left !== undefined && left >= 0 && idx !== null && idx !== undefined;
        onCursor(inside ? idx : null, inside ? left + plot.bbox.left / uPlot.pxRatio : 0);
      },
    ];
  }
  if (Object.keys(hooks).length > 0) options.hooks = hooks;
  if (yRange !== undefined && (yRange[0] !== null || yRange[1] !== null)) {
    const [low, high] = yRange;
    options.scales = {
      ...options.scales,
      x: { time: true },
      y: {
        range: (_plot, dataMin, dataMax) => {
          const [auto0, auto1] = uPlot.rangeNum(dataMin, dataMax, 0.1, true);
          return [low ?? auto0, high ?? auto1];
        },
      },
    };
  }
  return options;
}

/**
 * A time chart (uPlot) with the theme's colours. One plot per component: it is resized with its
 * container, rebuilt with the new colours when the theme changes and destroyed with the component.
 * The legend sits below the plot and wraps, so it never overflows a narrow screen; touching the plot
 * moves the cursor and shows the values of that instant in the legend.
 */
export function TimeSeriesChart({
  series,
  data,
  height = DEFAULT_CHART_HEIGHT,
  yRange,
  label,
  markers,
  legend = true,
  zoom = null,
  onZoom,
  onCursor,
  cursorIndex,
  look = 'framed',
  stacked = false,
}: TimeSeriesChartProps) {
  const host = useRef<HTMLDivElement>(null);
  const plot = useRef<uPlot | null>(null);
  const latest = useRef<ChartData>(data);
  const zoomRef = useRef(zoom);
  // The page's handlers are read at the moment they are called, so a new function never rebuilds the plot.
  const handlers = useRef({ onZoom, onCursor });
  const [themeVersion, setThemeVersion] = useState(0);
  const wholeBars = look === 'clean' && series.some((entry) => entry.kind === 'bars');
  const hasZoomHandler = onZoom !== undefined;
  const hasCursorHandler = onCursor !== undefined;

  useEffect(() => {
    handlers.current = { onZoom, onCursor };
  });

  /** Shows the window of the zoom, or all the data when there is none. */
  const applyZoom = useCallback((target: uPlot, values: ChartData, window: readonly [number, number] | null) => {
    if (window !== null) target.setScale('x', { min: window[0], max: window[1] });
    else if (wholeBars && (values[0]?.length ?? 0) > 1) {
      // Room for the first and the last bar, which stand on the ends of the axis.
      const times = values[0] ?? [];
      const [first, second, last] = [times[0] ?? 0, times[1] ?? 0, times.at(-1) ?? 0];
      target.setScale('x', { min: first - (second - first) / 2, max: last + (second - first) / 2 });
    } else fitSinglePoint(target, values);
  }, [wholeBars]);

  useEffect(() => {
    latest.current = data;
    if (plot.current !== null) {
      plot.current.setData(data as uPlot.AlignedData, zoomRef.current === null);
      applyZoom(plot.current, data, zoomRef.current);
    }
  }, [data, applyZoom]);

  useEffect(() => {
    zoomRef.current = zoom;
    if (plot.current === null) return;
    if (zoom === null) plot.current.setData(latest.current as uPlot.AlignedData, true);
    applyZoom(plot.current, latest.current, zoom);
  }, [zoom, applyZoom]);

  useEffect(() => {
    const target = plot.current;
    const times = latest.current[0];
    if (target === null || cursorIndex === undefined) return;
    const time = cursorIndex === null ? undefined : times?.[cursorIndex];
    if (time === undefined || time === null) target.setCursor({ left: -10, top: -10 });
    else target.setCursor({ left: target.valToPos(time, 'x'), top: 10 });
  }, [cursorIndex]);

  // The theme is the `data-theme` attribute of the page (app/theme.ts): a change rebuilds the colours.
  useEffect(() => {
    const observer = new MutationObserver(() => {
      setThemeVersion((version) => version + 1);
    });
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    return () => {
      observer.disconnect();
    };
  }, []);

  useEffect(() => {
    const element = host.current;
    if (element === null) return undefined;
    const created = new uPlot(
      buildOptions({
        series,
        width: element.clientWidth || FALLBACK_WIDTH,
        height,
        yRange,
        color: readToken,
        markers,
        legend,
        onSelect: handlers.current.onZoom === undefined ? undefined : (selected) => handlers.current.onZoom?.(selected),
        onCursor: handlers.current.onCursor === undefined ? undefined : (index, left) => handlers.current.onCursor?.(index, left),
        look,
        stacked,
      }),
      latest.current as uPlot.AlignedData,
      element,
    );
    plot.current = created;
    applyZoom(created, latest.current, zoomRef.current);
    const observer =
      typeof ResizeObserver === 'undefined'
        ? null
        : new ResizeObserver(() => {
            const width = element.clientWidth;
            if (width > 0) created.setSize({ width, height });
          });
    observer?.observe(element);
    return () => {
      observer?.disconnect();
      created.destroy();
      plot.current = null;
    };
  }, [series, height, yRange, themeVersion, markers, legend, look, stacked, applyZoom, hasZoomHandler, hasCursorHandler]);

  return (
    <div className="ts-chart" ref={host} role="group" aria-label={label} data-points={data[0]?.length ?? 0} data-markers={markers?.length ?? 0} />
  );
}
