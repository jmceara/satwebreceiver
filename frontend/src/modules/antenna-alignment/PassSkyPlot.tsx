// SPDX-License-Identifier: GPL-3.0-or-later

import type { Pass } from '../../api/types';
import { compassPoint } from '../../components/indicatorGeometry';
import { useI18n } from '../../i18n/useI18n';
import { SKY_CENTRE, SKY_RADIUS, maskPath, skyPath, skyPoint } from './passesModel';

/** Elevation rings of the plot, degrees. */
const RINGS = [0, 30, 60] as const;

/**
 * The polar sky plot of one pass (task 208): the zenith in the centre, the horizon on the outer circle, north up. The
 * path is a solid line, the rise a circle, the set a square, the highest point a filled diamond; the horizon mask is a
 * dashed line. Shape and dash carry the meaning, the colour only repeats it, and the label of the image says it in words.
 */
export function PassSkyPlot({
  pass,
  satelliteName,
  mask,
}: {
  readonly pass: Pass;
  readonly satelliteName: string;
  readonly mask: readonly { readonly azimuthDeg: number; readonly elevationDeg: number }[];
}) {
  const { t, formatNumber } = useI18n();
  const degrees = (value: number | null) =>
    value === null ? t('antennaAlignment.passes.zenith') : t('antennaAlignment.passes.degrees', { value: formatNumber(value, { maximumFractionDigits: 0 }) });
  const label = t('antennaAlignment.passes.plot.label', {
    name: satelliteName,
    rise: degrees(pass.rise.azimuthDeg),
    set: degrees(pass.set.azimuthDeg),
    max: formatNumber(pass.maxElevationDeg, { maximumFractionDigits: 1 }),
    at: degrees(pass.culmination.azimuthDeg),
  });
  const path = skyPath(pass.path);
  const masked = maskPath(mask);
  const rise = pass.rise.azimuthDeg === null ? null : skyPoint(pass.rise.azimuthDeg, pass.rise.elevationDeg);
  const set = pass.set.azimuthDeg === null ? null : skyPoint(pass.set.azimuthDeg, pass.set.elevationDeg);
  const top =
    pass.culmination.azimuthDeg === null ? SKY_CENTRE : skyPoint(pass.culmination.azimuthDeg, pass.culmination.elevationDeg);
  const marks = [
    { azimuth: 0, text: t('indicators.compass.north') },
    { azimuth: 90, text: t('indicators.compass.east') },
    { azimuth: 180, text: t('indicators.compass.south') },
    { azimuth: 270, text: t('indicators.compass.west') },
  ];
  return (
    <div className="indicator pass-sky" data-testid="pass-sky-plot">
      <svg className="indicator-svg" viewBox="0 0 260 260" role="img" aria-label={label} focusable="false">
        {RINGS.map((elevation) => (
          <circle
            key={elevation}
            className={elevation === 0 ? 'indicator-dial' : 'indicator-reference pass-sky-ring'}
            cx={SKY_CENTRE.x}
            cy={SKY_CENTRE.y}
            r={(SKY_RADIUS * (90 - elevation)) / 90}
          />
        ))}
        {[0, 90].map((azimuth) => {
          const from = compassPoint(SKY_CENTRE, SKY_RADIUS, azimuth);
          const to = compassPoint(SKY_CENTRE, SKY_RADIUS, azimuth + 180);
          return <line key={azimuth} className="indicator-tick" x1={from.x} y1={from.y} x2={to.x} y2={to.y} />;
        })}
        {RINGS.filter((elevation) => elevation > 0).map((elevation) => {
          const at = skyPoint(45, elevation);
          return (
            <text key={elevation} className="indicator-text indicator-text-small indicator-text-muted" x={at.x + 3} y={at.y} dominantBaseline="central">
              {t('antennaAlignment.passes.degrees', { value: formatNumber(elevation) })}
            </text>
          );
        })}
        {masked !== '' && <path className="indicator-mask pass-sky-mask" d={masked} data-shape="mask" />}
        {path !== '' && <path className="pass-sky-path" d={path} data-shape="path" />}
        {rise !== null && <circle className="pass-sky-rise" cx={rise.x} cy={rise.y} r={6} data-shape="rise" />}
        {set !== null && <rect className="pass-sky-set" x={set.x - 5} y={set.y - 5} width={10} height={10} data-shape="set" />}
        <path
          className="pass-sky-top"
          d={`M${String(top.x)} ${String(top.y - 7)} L${String(top.x + 7)} ${String(top.y)} L${String(top.x)} ${String(top.y + 7)} L${String(top.x - 7)} ${String(top.y)} Z`}
          data-shape="culmination"
        />
        {marks.map((mark) => {
          const at = compassPoint(SKY_CENTRE, SKY_RADIUS + 16, mark.azimuth);
          return (
            <text key={mark.azimuth} className="indicator-text indicator-mark" x={at.x} y={at.y} textAnchor="middle" dominantBaseline="central">
              {mark.text}
            </text>
          );
        })}
      </svg>
      <ul className="indicator-legend">
        <li>
          <svg className="legend-swatch" viewBox="0 0 28 12" aria-hidden="true" focusable="false">
            <line className="pass-sky-path" x1="2" y1="6" x2="26" y2="6" />
          </svg>
          {t('antennaAlignment.passes.plot.path')}
        </li>
        <li>
          <svg className="legend-swatch" viewBox="0 0 28 12" aria-hidden="true" focusable="false">
            <circle className="pass-sky-rise" cx="8" cy="6" r="4.5" />
            <rect className="pass-sky-set" x="16" y="2" width="8" height="8" />
          </svg>
          {t('antennaAlignment.passes.plot.ends')}
        </li>
        <li>
          <svg className="legend-swatch" viewBox="0 0 28 12" aria-hidden="true" focusable="false">
            <path className="pass-sky-top" d="M14 1 L19 6 L14 11 L9 6 Z" />
          </svg>
          {t('antennaAlignment.passes.plot.top')}
        </li>
        {masked !== '' && (
          <li>
            <svg className="legend-swatch" viewBox="0 0 28 12" aria-hidden="true" focusable="false">
              <line className="indicator-mask" x1="2" y1="6" x2="26" y2="6" />
            </svg>
            {t('antennaAlignment.passes.plot.mask')}
          </li>
        )}
      </ul>
      <p className="indicator-note">{t('antennaAlignment.passes.plot.note')}</p>
    </div>
  );
}
