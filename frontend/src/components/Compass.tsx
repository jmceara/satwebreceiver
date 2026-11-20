// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';
import { IndicatorLegend, type LegendItem } from './IndicatorLegend';
import { compassPoint, normalizeDegrees, ringSegmentPath, svgNumber, type Point } from './indicatorGeometry';

const CENTRE: Point = { x: 120, y: 120 };
const FACE_RADIUS = 92;
const BAND_INNER = 58;
const BAND_OUTER = 86;
const MARK_RADIUS = 107;

interface CompassProps {
  /** The true azimuth in degrees from true north, clockwise; `null` when it is undefined (the satellite is at the zenith). */
  readonly trueDeg: number | null;
  /** The magnetic azimuth; `null` or absent when no declination is known. */
  readonly magneticDeg?: number | null | undefined;
  /** Half of the tolerance in degrees, drawn as a band around the true azimuth; `null` or absent for none. It is an estimate. */
  readonly toleranceDeg?: number | null | undefined;
}

/**
 * A compass dial with N, E, S and W marks, a solid needle for the true azimuth, a dashed needle with
 * an open head for the magnetic azimuth, and a shaded arc for the tolerance. The needles differ by
 * shape and dash and are named in a text legend, so colour is never the only key. The picture is one
 * image whose label states the values in words.
 */
export function Compass({ trueDeg, magneticDeg, toleranceDeg }: CompassProps) {
  const { t, formatNumber } = useI18n();
  const degrees = (value: number) => formatNumber(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const magnetic = magneticDeg ?? null;
  const tolerance = toleranceDeg !== null && toleranceDeg !== undefined && toleranceDeg > 0 ? Math.min(toleranceDeg, 180) : null;
  const trueAngle = trueDeg === null ? null : normalizeDegrees(trueDeg);
  const magneticAngle = magnetic === null ? null : normalizeDegrees(magnetic);

  const label = [
    trueAngle === null
      ? t('indicators.compass.ariaUndefined')
      : t('indicators.compass.ariaTrue', { value: degrees(trueAngle) }),
    trueAngle !== null && magneticAngle !== null
      ? t('indicators.compass.ariaMagnetic', { value: degrees(magneticAngle) })
      : null,
    trueAngle !== null && tolerance !== null ? t('indicators.tolerance.aria', { value: degrees(tolerance) }) : null,
  ]
    .filter((part): part is string => part !== null)
    .join(' ');

  const legend: LegendItem[] = [];
  if (trueAngle !== null) legend.push({ kind: 'needle', text: t('indicators.compass.legendTrue') });
  if (trueAngle !== null && magneticAngle !== null) {
    legend.push({ kind: 'dashed-needle', text: t('indicators.compass.legendMagnetic') });
  }
  if (trueAngle !== null && tolerance !== null) {
    legend.push({ kind: 'band', text: t('indicators.tolerance.legend', { value: degrees(tolerance) }) });
  }

  const ticks = Array.from({ length: 36 }, (_, index) => index * 10);
  const marks = [
    { azimuth: 0, text: t('indicators.compass.north') },
    { azimuth: 90, text: t('indicators.compass.east') },
    { azimuth: 180, text: t('indicators.compass.south') },
    { azimuth: 270, text: t('indicators.compass.west') },
  ];
  const bandPath =
    trueAngle !== null && tolerance !== null
      ? ringSegmentPath(
          (radius, angle) => compassPoint(CENTRE, radius, angle),
          BAND_INNER,
          BAND_OUTER,
          trueAngle - tolerance,
          trueAngle + tolerance,
          true,
        )
      : null;

  return (
    <div className="indicator indicator-compass">
      <svg className="indicator-svg" viewBox="0 0 240 240" role="img" aria-label={label} focusable="false">
        <circle className="indicator-dial" cx={CENTRE.x} cy={CENTRE.y} r={FACE_RADIUS} />
        {ticks.map((azimuth) => {
          const major = azimuth % 90 === 0;
          const from = compassPoint(CENTRE, FACE_RADIUS, azimuth);
          const to = compassPoint(CENTRE, FACE_RADIUS - (major ? 10 : azimuth % 30 === 0 ? 7 : 4), azimuth);
          return (
            <line
              key={azimuth}
              className={major ? 'indicator-tick indicator-tick-major' : 'indicator-tick'}
              x1={from.x}
              y1={from.y}
              x2={to.x}
              y2={to.y}
            />
          );
        })}
        {bandPath !== null && <path className="indicator-band" d={bandPath} data-band="tolerance" />}
        {marks.map((mark) => {
          const at = compassPoint(CENTRE, MARK_RADIUS, mark.azimuth);
          return (
            <text key={mark.azimuth} className="indicator-text indicator-mark" x={at.x} y={at.y} textAnchor="middle" dominantBaseline="central">
              {mark.text}
            </text>
          );
        })}
        {magneticAngle !== null && trueAngle !== null && (
          <g transform={`rotate(${String(svgNumber(magneticAngle))} ${String(CENTRE.x)} ${String(CENTRE.y)})`} data-needle="magnetic" data-angle={svgNumber(magneticAngle)}>
            <line className="needle-magnetic" x1={CENTRE.x} y1={CENTRE.y} x2={CENTRE.x} y2={54} />
            <polygon className="needle-magnetic-head" points={`${String(CENTRE.x)},36 ${String(CENTRE.x - 8)},56 ${String(CENTRE.x + 8)},56`} />
          </g>
        )}
        {trueAngle !== null && (
          <g transform={`rotate(${String(svgNumber(trueAngle))} ${String(CENTRE.x)} ${String(CENTRE.y)})`} data-needle="true" data-angle={svgNumber(trueAngle)}>
            <polygon
              className="needle-true"
              points={`${String(CENTRE.x)},38 ${String(CENTRE.x + 8)},112 ${String(CENTRE.x)},130 ${String(CENTRE.x - 8)},112`}
            />
          </g>
        )}
        <circle className="indicator-hub" cx={CENTRE.x} cy={CENTRE.y} r={5} />
      </svg>
      {legend.length > 0 && <IndicatorLegend items={legend} label={t('indicators.legend')} />}
    </div>
  );
}
