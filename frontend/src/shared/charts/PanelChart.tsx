// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';

import { useI18n } from '../../i18n/useI18n';
import { formatPlain } from './historyModel';

const LEFT = 48;
const RIGHT = 10;
const TOP = 8;
const BOTTOM = 24;
const FALLBACK_WIDTH = 320;
const MINUTES = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440, 2880] as const;

/** The ends and the step of an axis on round numbers. */
export function axisOf(low: number, high: number, zero: boolean): { readonly low: number; readonly high: number; readonly step: number } {
  const from = zero ? Math.min(0, low) : low;
  const to = zero ? Math.max(0, high) : high;
  const raw = (to - from || 1) / 3.2;
  const size = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((factor) => factor * size).find((value) => value >= raw) ?? size * 10;
  const bottom = Math.floor(from / step + 1e-9) * step;
  const top = Math.ceil(to / step - 1e-9) * step;
  return { low: bottom, high: top === bottom ? bottom + step : top, step };
}

/**
 * A small chart of one series inside a panel with colours of its own (task 414): SVG, so it takes the colours of the box it stands in,
 * with a cursor for the pointer and the arrow keys. A gap (`null`) is drawn as a gap.
 */
export function PanelChart({
  label,
  unit,
  times,
  values,
  from,
  to,
  height,
  color,
  area = false,
}: {
  /** Already translated. */
  readonly label: string;
  readonly unit: string;
  /** Unix seconds. */
  readonly times: readonly number[];
  readonly values: readonly (number | null)[];
  readonly from: number;
  readonly to: number;
  readonly height: number;
  /** A CSS colour, such as `var(--series-1)`. */
  readonly color: string;
  readonly area?: boolean;
}) {
  const { t, formatNumber } = useI18n();
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(FALLBACK_WIDTH);
  const [cursor, setCursor] = useState<number | null>(null);
  useEffect(() => {
    const element = box.current;
    if (element === null) return undefined;
    if (element.clientWidth > 0) setWidth(element.clientWidth);
    if (typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(() => {
      if (element.clientWidth > 0) setWidth(element.clientWidth);
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  const present = values.filter((value): value is number => value !== null);
  if (present.length === 0) return <div ref={box} className="panel-chart" style={{ height }}><p className="hchart-empty">{t('charts.noValues')}</p></div>;

  const axis = axisOf(Math.min(...present), Math.max(...present), area);
  const plotWidth = Math.max(1, width - LEFT - RIGHT);
  const plotHeight = height - TOP - BOTTOM;
  const x = (time: number) => LEFT + ((time - from) / Math.max(1, to - from)) * plotWidth;
  const y = (value: number) => TOP + ((axis.high - value) / (axis.high - axis.low)) * plotHeight;
  const digits = Math.max(0, Math.min(3, Math.ceil(-Math.log10(axis.step) - 1e-9)) + (/^25/.test(axis.step.toExponential(1).replace('.', '')) ? 1 : 0));
  const lines = Array.from({ length: Math.round((axis.high - axis.low) / axis.step) + 1 }, (_, index) => axis.low + index * axis.step);
  const tick = (MINUTES.find((minutes) => (to - from) / (minutes * 60) <= plotWidth / 78) ?? 2880) * 60;
  const marks: number[] = [];
  for (let time = Math.ceil(from / tick) * tick; time <= to; time += tick) if (x(time) > LEFT + 16 && x(time) < width - 26) marks.push(time);
  const iso = (time: number) => new Date(time * 1000).toISOString();
  const text = (value: number | null) => (value === null ? '—' : `${formatPlain(value, formatNumber)}${unit === '' ? '' : ` ${unit}`}`);

  const segments: string[] = [];
  let open: { x: number; y: number }[] = [];
  const close = () => {
    const first = open[0];
    const last = open.at(-1);
    if (first !== undefined && last !== undefined) segments.push(open.map((entry, index) => `${index === 0 ? 'M' : 'L'}${entry.x.toFixed(1)} ${entry.y.toFixed(1)}`).join('') + (open.length === 1 ? 'h0.01' : ''));
    open = [];
  };
  values.forEach((value, index) => {
    const time = times[index] ?? 0;
    if (value === null || time < from || time > to) close();
    else open.push({ x: x(time), y: y(value) });
  });
  close();
  const base = y(Math.min(axis.high, Math.max(axis.low, 0))).toFixed(1);

  const at = cursor === null ? null : Math.min(cursor, times.length - 1);
  const time = at === null ? undefined : times[at];
  const value = at === null ? null : (values[at] ?? null);
  function onPointerMove(event: PointerEvent<HTMLDivElement>) {
    const left = event.currentTarget.getBoundingClientRect().left;
    const moment = from + ((event.clientX - left - LEFT) / plotWidth) * (to - from);
    let nearest = 0;
    times.forEach((entry, index) => {
      if (Math.abs(entry - moment) < Math.abs((times[nearest] ?? 0) - moment)) nearest = index;
    });
    setCursor(nearest);
  }
  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const last = times.length - 1;
    const now = at ?? last + 1;
    if (event.key === 'ArrowLeft') setCursor(Math.max(0, now - 1));
    else if (event.key === 'ArrowRight') setCursor(Math.min(last, now + 1));
    else if (event.key === 'Home') setCursor(0);
    else if (event.key === 'End') setCursor(last);
    else if (event.key === 'Escape' && cursor !== null) setCursor(null);
    else return;
    event.preventDefault();
  }
  const leave = () => {
    setCursor(null);
  };
  const latest = [...values].reverse().find((entry) => entry !== null) ?? null;
  const mean = present.reduce((sum, entry) => sum + entry, 0) / present.length;
  return (
    <div
      ref={box}
      className="panel-chart"
      tabIndex={0}
      role="group"
      aria-label={`${t('charts.summary.series', { label, latest: text(latest), min: text(Math.min(...present)), mean: text(mean), max: text(Math.max(...present)) })} ${t('charts.panelKeys')}`}
      aria-keyshortcuts="ArrowLeft ArrowRight Home End"
      onPointerMove={onPointerMove}
      onPointerLeave={leave}
      onBlur={leave}
      onKeyDown={onKeyDown}
    >
      <svg height={height} viewBox={`0 0 ${String(width)} ${String(height)}`} aria-hidden="true" focusable="false">
        {lines.map((line) => (
          <g key={line}>
            <path d={`M${String(LEFT)} ${y(line).toFixed(1)}H${String(width - RIGHT)}`} className="panel-chart-grid" />
            <text x={LEFT - 7} y={y(line) + 4} textAnchor="end">{formatNumber(Math.abs(line) < 1e-9 ? 0 : line, { minimumFractionDigits: digits, maximumFractionDigits: digits })}</text>
          </g>
        ))}
        {marks.map((mark) => (
          <text key={mark} x={x(mark)} y={height - 5} textAnchor="middle">{tick >= 43_200 && iso(mark).slice(11, 13) === '00' ? iso(mark).slice(5, 10) : iso(mark).slice(11, 16)}</text>
        ))}
        {area && segments.map((path) => <path key={`area-${path}`} d={`${path}V${base}H${path.slice(1, path.indexOf(' '))}Z`} fill={color} opacity=".2" />)}
        {segments.map((path) => <path key={path} d={path} fill="none" stroke={color} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />)}
        {time !== undefined && (
          <>
            <path d={`M${x(time).toFixed(1)} ${String(TOP)}V${String(TOP + plotHeight)}`} className="panel-chart-cursor" />
            {value !== null && <circle cx={x(time)} cy={y(value)} r="4.5" fill={color} className="panel-chart-dot" />}
          </>
        )}
      </svg>
      {time !== undefined && (
        <div className="panel-chart-tip" data-side={x(time) > width / 2 ? 'left' : 'right'} style={{ left: `${x(time).toFixed(0)}px` }} role="status">
          <span>{`${iso(time).slice(5, 10)} ${iso(time).slice(11, 16)} UTC`}</span>
          <b>{text(value)}</b>
        </div>
      )}
    </div>
  );
}
