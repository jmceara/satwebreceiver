// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';
import { elevationPoint, ringSegmentPath, svgNumber, type Point } from './indicatorGeometry';

const CENTRE: Point = { x: 24, y: 112 };
const RADIUS = 150;

interface TiltGaugeProps {
  /** The tilt of the antenna now, degrees above the horizon; `null` when no tilt is read. */
  readonly tiltDeg: number | null;
  /** The elevation to point at, degrees; `null` when there is no target. */
  readonly targetDeg: number | null;
  /** Half of the tolerance in degrees. */
  readonly toleranceDeg: number;
}

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

/**
 * The tilt gauge of the phone alignment: a quarter dial from the horizon to the zenith with the target as a mark
 * and a band, and the tilt of the antenna as a needle. The needle is thick and square-ended, the target thin and
 * dashed, so the two differ by shape and not by colour alone; the state is written under the gauge by the page.
 */
export function TiltGauge({ tiltDeg, targetDeg, toleranceDeg }: TiltGaugeProps) {
  const { t, formatNumber } = useI18n();
  const whole = (value: number) => formatNumber(Math.round(value), { maximumFractionDigits: 0 });
  const point = (radius: number, angle: number) => elevationPoint(CENTRE, radius, angle);
  const needle = tiltDeg === null ? null : clamp(tiltDeg, 0, 90);
  const target = targetDeg === null ? null : clamp(targetDeg, 0, 90);
  const on = tiltDeg !== null && targetDeg !== null && Math.abs(targetDeg - tiltDeg) <= toleranceDeg;

  const label = [
    tiltDeg === null ? t('indicators.tilt.ariaNone') : t('indicators.tilt.ariaTilt', { value: whole(tiltDeg) }),
    targetDeg === null ? t('indicators.tilt.ariaNoTarget') : t('indicators.tilt.ariaTarget', { value: whole(targetDeg) }),
  ].join(' ');

  const rim = point(RADIUS, 90);
  const horizon = point(RADIUS, 0);
  const band =
    target !== null && toleranceDeg > 0
      ? ringSegmentPath(point, RADIUS - 24, RADIUS - 6, clamp(target - toleranceDeg, 0, 90), clamp(target + toleranceDeg, 0, 90), false)
      : null;
  const targetEnd = target === null ? null : point(RADIUS, target);
  const needleEnd = needle === null ? null : point(RADIUS - 8, needle);
  const ticks = Array.from({ length: 10 }, (_, index) => (index + 1) * 10);

  return (
    <div className="indicator indicator-tilt">
      <svg className="indicator-svg" viewBox="0 0 260 130" role="img" aria-label={label} focusable="false" data-tilt={needle === null ? '' : svgNumber(needle)}>
        <path
          className="indicator-dial"
          d={`M ${String(CENTRE.x)} ${String(CENTRE.y)} L ${String(horizon.x)} ${String(horizon.y)} A ${String(RADIUS)} ${String(RADIUS)} 0 0 0 ${String(rim.x)} ${String(rim.y)} Z`}
        />
        {ticks.map((angle) => {
          const from = point(RADIUS, angle);
          const to = point(RADIUS - 12, angle);
          const text = point(RADIUS - 26, angle);
          return (
            <g key={angle}>
              <line className="indicator-tick indicator-tick-major" x1={from.x} y1={from.y} x2={to.x} y2={to.y} />
              <text className="indicator-text indicator-text-muted indicator-text-small" x={text.x} y={text.y} textAnchor="middle" dominantBaseline="central">
                {angle}
              </text>
            </g>
          );
        })}
        {band !== null && <path className="indicator-band" d={band} data-band="tolerance" />}
        {targetEnd !== null && (
          <line className="dial-target-line" x1={CENTRE.x} y1={CENTRE.y} x2={targetEnd.x} y2={targetEnd.y} data-mark="target" data-angle={svgNumber(target ?? 0)} />
        )}
        {needleEnd !== null && (
          <line className={on ? 'tilt-needle tilt-needle-on' : 'tilt-needle'} x1={CENTRE.x} y1={CENTRE.y} x2={needleEnd.x} y2={needleEnd.y} data-needle="tilt" />
        )}
        <circle className="indicator-hub" cx={CENTRE.x} cy={CENTRE.y} r={8} />
      </svg>
    </div>
  );
}
