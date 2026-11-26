// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';
import type { QualityThresholds, QualityWord } from './fieldQuality';

const CENTRE = { x: 130, y: 128 };
const RADIUS = 108;

/** The point of the arc at `percent` (0 at the left end, 100 at the right end, over the top). */
function arcPoint(percent: number, radius: number): { x: number; y: number } {
  const angle = Math.PI - (Math.min(100, Math.max(0, percent)) / 100) * Math.PI;
  return { x: CENTRE.x + radius * Math.cos(angle), y: CENTRE.y - radius * Math.sin(angle) };
}

const number = (value: number) => String(Math.round(value * 10) / 10);

/** The path of the arc from 0 % to `percent` (never more than a half circle, so the large-arc flag is 0). */
function arcPath(percent: number): string {
  const from = arcPoint(0, RADIUS);
  const to = arcPoint(percent, RADIUS);
  return `M ${number(from.x)} ${number(from.y)} A ${String(RADIUS)} ${String(RADIUS)} 0 0 1 ${number(to.x)} ${number(to.y)}`;
}

interface QualityGaugeProps {
  /** The score, whole percent; `null` without a score. */
  readonly percent: number | null;
  readonly word: QualityWord | null;
  readonly thresholds: QualityThresholds;
  /** The best score of the session; `null` before any. */
  readonly best: number | null;
}

/**
 * The arc gauge of the Signal mode (task 335): a half circle from 0 % to 100 % filled up to the score in the colour of its
 * word, a mark at each threshold (where *fair*, *good* and *excellent* start) and a dot at the best score of the session. The
 * score and the word are written by the view in the middle, so the colour is never the only key.
 */
export function QualityGauge({ percent, word, thresholds, best }: QualityGaugeProps) {
  const marks = (['fair', 'good', 'excellent'] as const).map((name) => ({ name, value: thresholds[name] }));
  const bestPoint = best === null ? null : arcPoint(best, RADIUS);
  return (
    <svg className="field-gauge-svg" viewBox="0 0 260 150" aria-hidden="true" focusable="false" data-percent={percent === null ? '' : String(percent)}>
      <path className="field-gauge-track" d={arcPath(100)} />
      {percent !== null && percent > 0 && <path className={`field-gauge-fill field-fill-${word ?? 'none'}`} d={arcPath(percent)} data-part="fill" />}
      {marks.map((mark) => {
        const inner = arcPoint(mark.value, RADIUS - 14);
        const outer = arcPoint(mark.value, RADIUS + 14);
        return <line key={mark.name} className="field-gauge-mark" x1={inner.x} y1={inner.y} x2={outer.x} y2={outer.y} data-mark={mark.name} data-at={String(mark.value)} />;
      })}
      {bestPoint !== null && <circle className="field-gauge-best" cx={bestPoint.x} cy={bestPoint.y} r={7} data-part="best" data-at={String(best)} />}
    </svg>
  );
}

const WIDTH = 300;
const HEIGHT = 56;

interface QualityLineProps {
  /** The scores of the last minute, oldest first; `null` for a reading without a score. */
  readonly scores: readonly (number | null)[];
  /** How many readings the line holds at most: the line is drawn over this many slots. */
  readonly slots: number;
}

/** The quality over the last minute: a line over `slots` readings, broken where a reading had no score. Kept in memory only. */
export function QualityLine({ scores, slots }: QualityLineProps) {
  const { t } = useI18n();
  const step = WIDTH / Math.max(1, slots - 1);
  // Newest at the right edge: a short history starts in the middle and fills toward the left.
  const offset = (slots - scores.length) * step;
  const segments: string[] = [];
  let open: string[] = [];
  // A segment of one reading is drawn as a dot: its point twice, with round caps.
  const close = () => {
    if (open.length > 0) segments.push((open.length === 1 ? [...open, ...open] : open).join(' '));
    open = [];
  };
  scores.forEach((value, index) => {
    if (value === null) {
      close();
      return;
    }
    const x = offset + index * step;
    const y = HEIGHT - 4 - (Math.min(100, Math.max(0, value)) / 100) * (HEIGHT - 8);
    open.push(`${number(x)},${number(y)}`);
  });
  close();
  const label = scores.some((value) => value !== null) ? t('antennaAlignment.fieldView.signalView.minute') : t('antennaAlignment.fieldView.signalView.minuteNone');
  return (
    <svg className="field-minute" viewBox={`0 0 ${String(WIDTH)} ${String(HEIGHT)}`} role="img" aria-label={label} focusable="false" data-readings={String(scores.length)} data-testid="field-minute">
      <line className="field-minute-base" x1={0} y1={HEIGHT - 2} x2={WIDTH} y2={HEIGHT - 2} />
      {segments.map((points, index) => (
        <polyline key={index} className="field-minute-line" points={points} fill="none" />
      ))}
    </svg>
  );
}
