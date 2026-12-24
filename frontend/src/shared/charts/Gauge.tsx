// SPDX-License-Identifier: GPL-3.0-or-later

import type { ThresholdState } from './historyModel';

const RADIUS = 48;
const CENTER_X = 60;
const CENTER_Y = 58;
/** The arc is three quarters of a circle, open at the bottom. */
const START = 135;
const SWEEP = 270;

/** A point at a distance from the centre: 0 is the start of the arc (bottom left), 1 its end (bottom right). */
function pointAt(fraction: number, radius: number): { readonly x: number; readonly y: number } {
  const angle = ((START + SWEEP * fraction) * Math.PI) / 180;
  return { x: Math.round((CENTER_X + radius * Math.cos(angle)) * 100) / 100, y: Math.round((CENTER_Y + radius * Math.sin(angle)) * 100) / 100 };
}

function arc(from: number, to: number): string {
  const start = pointAt(from, RADIUS);
  const end = pointAt(to, RADIUS);
  return `M${String(start.x)} ${String(start.y)} A${String(RADIUS)} ${String(RADIUS)} 0 ${(to - from) * SWEEP > 180 ? '1' : '0'} 1 ${String(end.x)} ${String(end.y)}`;
}

/**
 * A dial of the project (inline SVG): the track, the arc up to the value, the value in the middle and the marks of the thresholds
 * the monitor defines. It is a `meter` for assistive technology; colour is never the only mark of a warning (the widget writes
 * the state under the dial). Without a value the track stays empty and a dash is written.
 */
export function Gauge({
  value,
  min,
  max,
  state,
  label,
  valueText,
  unit = '',
  marks = [],
}: {
  readonly value: number | null;
  readonly min: number;
  readonly max: number;
  readonly state: ThresholdState | null;
  /** Already translated name of the measurement. */
  readonly label: string;
  /** The value as text, without its unit. */
  readonly valueText: string;
  readonly unit?: string;
  /** Values of the thresholds, drawn as marks inside the track. */
  readonly marks?: readonly number[];
}) {
  const span = max - min;
  const fraction = value === null || span <= 0 ? 0 : Math.min(1, Math.max(0, (value - min) / span));
  const text = `${valueText}${unit === '' ? '' : ` ${unit}`}`;
  return (
    <div
      className="gauge"
      {...(value === null
        ? { role: 'img', 'aria-label': `${label}: —` }
        : { role: 'meter', 'aria-label': label, 'aria-valuemin': min, 'aria-valuemax': max, 'aria-valuenow': value, 'aria-valuetext': text })}
      data-state={state ?? 'none'}
    >
      <svg viewBox="0 0 120 104" aria-hidden="true" focusable="false">
        <path d={arc(0, 1)} className="gauge-track" />
        {fraction > 0 && <path d={arc(0, fraction)} className="gauge-value" />}
        {marks.map((mark) => {
          const at = span <= 0 ? 0 : (mark - min) / span;
          if (at <= 0 || at >= 1) return null;
          const inner = pointAt(at, RADIUS - 11);
          const outer = pointAt(at, RADIUS - 7);
          return <line key={mark} x1={inner.x} y1={inner.y} x2={outer.x} y2={outer.y} className="gauge-mark" />;
        })}
        <text x={CENTER_X} y={63} className="gauge-value-text" data-long={valueText.length > 6}>
          {valueText}
        </text>
        <text x={CENTER_X} y={80} className="gauge-unit">
          {unit}
        </text>
      </svg>
    </div>
  );
}
