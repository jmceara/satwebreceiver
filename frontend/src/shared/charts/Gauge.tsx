// SPDX-License-Identifier: GPL-3.0-or-later

import type { ThresholdState } from './historyModel';

const RADIUS = 52;
const CENTER = 60;

/** A point on the arc: 0 is the left end, 1 the right end of the half circle. */
function pointAt(fraction: number): { readonly x: number; readonly y: number } {
  const angle = Math.PI * (1 - fraction);
  return { x: Math.round((CENTER + RADIUS * Math.cos(angle)) * 100) / 100, y: Math.round((CENTER - RADIUS * Math.sin(angle)) * 100) / 100 };
}

function arc(from: number, to: number): string {
  const start = pointAt(from);
  const end = pointAt(to);
  return `M${String(start.x)} ${String(start.y)} A${String(RADIUS)} ${String(RADIUS)} 0 0 1 ${String(end.x)} ${String(end.y)}`;
}

/**
 * A half-circle gauge of the project (inline SVG): the track, the arc up to the value and the marks of the thresholds the
 * monitor defines. It is a `meter` for assistive technology, with the value in text beside it; colour is never the only
 * mark of a warning (the state is written under the value by the widget).
 */
export function Gauge({
  value,
  min,
  max,
  state,
  label,
  valueText,
  marks = [],
}: {
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly state: ThresholdState | null;
  /** Already translated name of the measurement. */
  readonly label: string;
  /** The value as text with its unit. */
  readonly valueText: string;
  /** Values of the warning and error thresholds, drawn as marks on the track. */
  readonly marks?: readonly number[];
}) {
  const span = max - min;
  const fraction = span <= 0 ? 0 : Math.min(1, Math.max(0, (value - min) / span));
  return (
    <div className="gauge" role="meter" aria-label={label} aria-valuemin={min} aria-valuemax={max} aria-valuenow={value} aria-valuetext={valueText} data-state={state ?? 'none'}>
      <svg viewBox="0 0 120 70" aria-hidden="true" focusable="false">
        <path d={arc(0, 1)} className="gauge-track" />
        {fraction > 0 && <path d={arc(0, fraction)} className="gauge-value" />}
        {marks.map((mark) => {
          const at = span <= 0 ? 0 : (mark - min) / span;
          if (at <= 0 || at >= 1) return null;
          const inner = pointAt(at);
          const outer = { x: CENTER + (inner.x - CENTER) * 1.14, y: CENTER + (inner.y - CENTER) * 1.14 };
          return <line key={mark} x1={inner.x} y1={inner.y} x2={outer.x} y2={outer.y} className="gauge-mark" />;
        })}
      </svg>
      <span className="gauge-value-text">{valueText}</span>
    </div>
  );
}
