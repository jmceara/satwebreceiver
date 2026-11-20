// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';
import { IndicatorLegend, type LegendItem } from './IndicatorLegend';
import { elevationPoint, ringSegmentPath, svgNumber, type Point } from './indicatorGeometry';

const CENTRE: Point = { x: 30, y: 142 };
const RADIUS = 118;
const BAND_INNER = 60;
const BAND_OUTER = 106;

interface ElevationGaugeProps {
  /** The elevation in degrees the satellite is judged on; negative below the horizon. */
  readonly elevationDeg: number;
  /** The lowest elevation the operator accepts, drawn as a dashed line. */
  readonly maskDeg: number;
  /** The elevation under which a low-elevation warning is given, drawn as a tick on the rim. */
  readonly thresholdDeg: number;
  /** Half of the tolerance in degrees, drawn as a band around the needle; `null` or absent for none. It is an estimate. */
  readonly toleranceDeg?: number | null | undefined;
}

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

/**
 * A quarter dial from the horizon (0 degrees) to the zenith (90 degrees) with a needle at the
 * elevation, the mask as a dashed line, the low-elevation threshold as a tick and the tolerance as a
 * shaded arc. A negative elevation puts the needle on the horizon and says "below the horizon" in
 * words and with a mark under the line. The label of the image states the values in words.
 */
export function ElevationGauge({ elevationDeg, maskDeg, thresholdDeg, toleranceDeg }: ElevationGaugeProps) {
  const { t, formatNumber } = useI18n();
  const degrees = (value: number) => formatNumber(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const whole = (value: number) => formatNumber(value, { maximumFractionDigits: 1 });
  const below = elevationDeg < 0;
  const needle = clamp(elevationDeg, 0, 90);
  const tolerance = toleranceDeg !== null && toleranceDeg !== undefined && toleranceDeg > 0 ? toleranceDeg : null;
  const mask = clamp(maskDeg, 0, 90);
  const threshold = clamp(thresholdDeg, 0, 90);

  const label = [
    t('indicators.elevation.aria', { value: degrees(elevationDeg) }),
    below ? t('indicators.elevation.ariaBelow') : null,
    t('indicators.elevation.ariaMask', { value: whole(maskDeg) }),
    t('indicators.elevation.ariaThreshold', { value: whole(thresholdDeg) }),
    tolerance === null ? null : t('indicators.tolerance.aria', { value: degrees(tolerance) }),
  ]
    .filter((part): part is string => part !== null)
    .join(' ');

  const legend: LegendItem[] = [
    { kind: 'needle', text: t('indicators.elevation.legendNeedle') },
    { kind: 'mask', text: t('indicators.elevation.legendMask', { value: whole(maskDeg) }) },
    { kind: 'threshold', text: t('indicators.elevation.legendThreshold', { value: whole(thresholdDeg) }) },
  ];
  if (tolerance !== null) legend.push({ kind: 'band', text: t('indicators.tolerance.legend', { value: degrees(tolerance) }) });

  const point = (radius: number, angle: number) => elevationPoint(CENTRE, radius, angle);
  const bandFrom = clamp(needle - (tolerance ?? 0), 0, 90);
  const bandTo = clamp(needle + (tolerance ?? 0), 0, 90);
  const bandPath = tolerance !== null && bandTo > bandFrom ? ringSegmentPath(point, BAND_INNER, BAND_OUTER, bandFrom, bandTo, false) : null;

  const rimEnd = point(RADIUS, 90);
  const horizonEnd = point(RADIUS, 0);
  const maskInner = point(0, mask);
  const maskOuter = point(RADIUS, mask);
  const maskLabel = point(RADIUS + 5, mask);
  const thresholdInner = point(RADIUS - 12, threshold);
  const thresholdOuter = point(RADIUS + 3, threshold);
  const thresholdLabel = point(RADIUS - 16, threshold);
  // A threshold close to the mask would put the two labels on top of each other: the threshold one moves down.
  const thresholdDy = Math.abs(threshold - mask) < 7 ? 12 : 0;
  const ticks = Array.from({ length: 10 }, (_, index) => (index + 1) * 10);
  const labels = [0, 30, 60, 90];
  const belowX = svgNumber(CENTRE.x + RADIUS * 0.55);

  return (
    <div className="indicator indicator-elevation">
      <svg className="indicator-svg" viewBox="0 0 240 172" role="img" aria-label={label} focusable="false">
        <path
          className="indicator-dial"
          d={`M ${String(CENTRE.x)} ${String(CENTRE.y)} L ${String(horizonEnd.x)} ${String(horizonEnd.y)} A ${String(RADIUS)} ${String(RADIUS)} 0 0 0 ${String(rimEnd.x)} ${String(rimEnd.y)} Z`}
        />
        {ticks.map((angle) => {
          const from = point(RADIUS, angle);
          const to = point(RADIUS - (angle % 30 === 0 ? 8 : 4), angle);
          return (
            <line
              key={angle}
              className={angle % 30 === 0 ? 'indicator-tick indicator-tick-major' : 'indicator-tick'}
              x1={from.x}
              y1={from.y}
              x2={to.x}
              y2={to.y}
            />
          );
        })}
        {bandPath !== null && <path className="indicator-band" d={bandPath} data-band="tolerance" />}
        <line className="indicator-horizon" x1={CENTRE.x - 10} y1={CENTRE.y} x2={horizonEnd.x} y2={horizonEnd.y} />
        <line className="indicator-mask" x1={maskInner.x} y1={maskInner.y} x2={maskOuter.x} y2={maskOuter.y} data-line="mask" data-angle={svgNumber(mask)} />
        <text className="indicator-text indicator-text-small" x={maskLabel.x} y={maskLabel.y} dominantBaseline="central">
          {t('indicators.elevation.maskMark', { value: whole(maskDeg) })}
        </text>
        <line
          className="indicator-threshold"
          x1={thresholdInner.x}
          y1={thresholdInner.y}
          x2={thresholdOuter.x}
          y2={thresholdOuter.y}
          data-line="threshold"
          data-angle={svgNumber(threshold)}
        />
        <text
          className="indicator-text indicator-text-small"
          x={thresholdLabel.x}
          y={thresholdLabel.y + thresholdDy}
          textAnchor="end"
          dominantBaseline="central"
        >
          {t('indicators.elevation.thresholdMark', { value: whole(thresholdDeg) })}
        </text>
        {labels.map((angle) => {
          const at = point(RADIUS + 10, angle);
          return (
            <text
              key={angle}
              className="indicator-text indicator-text-muted indicator-text-small"
              x={at.x}
              y={angle === 90 ? at.y + 4 : at.y + (angle === 0 ? 12 : 0)}
              textAnchor={angle === 90 ? 'middle' : 'start'}
              dominantBaseline="central"
            >
              {t('indicators.elevation.tickMark', { value: angle })}
            </text>
          );
        })}
        <g
          transform={`rotate(${String(svgNumber(-needle))} ${String(CENTRE.x)} ${String(CENTRE.y)})`}
          data-needle="elevation"
          data-angle={svgNumber(needle)}
          data-below={below ? 'true' : 'false'}
        >
          <polygon
            className={below ? 'needle-true needle-below' : 'needle-true'}
            points={`${String(CENTRE.x + RADIUS - 6)},${String(CENTRE.y)} ${String(CENTRE.x + 14)},${String(CENTRE.y - 8)} ${String(CENTRE.x - 6)},${String(CENTRE.y)} ${String(CENTRE.x + 14)},${String(CENTRE.y + 8)}`}
          />
        </g>
        <circle className="indicator-hub" cx={CENTRE.x} cy={CENTRE.y} r={5} />
        {below && (
          <g data-mark="below">
            <polygon className="indicator-below" points={`${String(belowX)},${String(CENTRE.y + 4)} ${String(belowX - 7)},${String(CENTRE.y + 16)} ${String(belowX + 7)},${String(CENTRE.y + 16)}`} />
            <text className="indicator-text indicator-text-small" x={belowX + 11} y={CENTRE.y + 12} dominantBaseline="central">
              {t('indicators.elevation.belowMark')}
            </text>
          </g>
        )}
      </svg>
      {below && (
        <p className="indicator-note" data-testid="elevation-below">
          {t('indicators.elevation.below')}
        </p>
      )}
      <IndicatorLegend items={legend} label={t('indicators.legend')} />
    </div>
  );
}
