// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';
import { compassPoint, normalizeDegrees, ringSegmentPath, shortestTurnDegrees, svgNumber, type Point } from './indicatorGeometry';

const CENTRE: Point = { x: 130, y: 130 };
const RIM = 124;

interface HeadingDialProps {
  /** Where the antenna points now, degrees clockwise from north; `null` when no heading is read. */
  readonly headingDeg: number | null;
  /** Where it must point, degrees clockwise from north; `null` when there is no target. */
  readonly targetDeg: number | null;
  /** Half of the tolerance in degrees: inside it the antenna is on target. */
  readonly toleranceDeg: number;
}

/**
 * The dial of the phone alignment: the dial turns so the heading is always at the top, the target is a mark on
 * the rim with a tolerance band, and a turn arc runs from the heading to the target. The state is also written
 * in the middle ("on target", or the degrees to turn with an arrow), so colour is never the only key.
 */
export function HeadingDial({ headingDeg, targetDeg, toleranceDeg }: HeadingDialProps) {
  const { t, formatNumber } = useI18n();
  const whole = (value: number) => formatNumber(Math.round(value), { maximumFractionDigits: 0 });
  const heading = headingDeg === null ? null : normalizeDegrees(headingDeg);
  const target = targetDeg === null ? null : normalizeDegrees(targetDeg);
  const delta = heading !== null && target !== null ? shortestTurnDegrees(heading, target) : null;
  const on = delta !== null && Math.abs(delta) <= toleranceDeg;

  const label = [
    heading === null ? t('indicators.dial.ariaNoHeading') : t('indicators.dial.ariaHeading', { value: whole(heading) }),
    target === null ? t('indicators.dial.ariaNoTarget') : t('indicators.dial.ariaTarget', { value: whole(target) }),
    delta === null ? null : on ? t('indicators.dial.ariaOn') : t(delta > 0 ? 'indicators.dial.ariaRight' : 'indicators.dial.ariaLeft', { value: whole(Math.abs(delta)) }),
  ]
    .filter((part): part is string => part !== null)
    .join(' ');

  const at = (radius: number, azimuth: number) => compassPoint(CENTRE, radius, azimuth);
  const ticks = Array.from({ length: 72 }, (_, index) => index * 5);
  // Every 30 degrees a label, as on the approved mockup: the cardinal letters (north in red) and the degrees between them.
  const cardinals: Readonly<Record<number, string>> = {
    0: t('indicators.compass.north'),
    90: t('indicators.compass.east'),
    180: t('indicators.compass.south'),
    270: t('indicators.compass.west'),
  };
  const marks = Array.from({ length: 12 }, (_, index) => index * 30).map((azimuth) => ({
    azimuth,
    text: cardinals[azimuth] ?? String(azimuth),
    cardinal: azimuth in cardinals,
  }));
  const band =
    target === null || toleranceDeg <= 0
      ? null
      : ringSegmentPath(at, RIM - 22, RIM - 4, target - toleranceDeg, target + toleranceDeg, true);
  const arc =
    heading !== null && delta !== null && !on
      ? (() => {
          const from = at(70, heading);
          const to = at(70, heading + delta);
          return `M ${String(from.x)} ${String(from.y)} A 70 70 0 ${Math.abs(delta) > 180 ? '1' : '0'} ${delta > 0 ? '1' : '0'} ${String(to.x)} ${String(to.y)}`;
        })()
      : null;
  const targetMark = target === null ? null : [at(RIM + 2, target), at(RIM - 24, target - 4), at(RIM - 24, target + 4)];

  return (
    <div className="indicator indicator-dial-phone">
      <svg className="indicator-svg" viewBox="0 0 260 260" role="img" aria-label={label} focusable="false" data-heading={heading === null ? '' : svgNumber(heading)}>
        <circle className="indicator-dial" cx={CENTRE.x} cy={CENTRE.y} r={RIM} />
        <g transform={`rotate(${String(svgNumber(heading === null ? 0 : -heading))} ${String(CENTRE.x)} ${String(CENTRE.y)})`} data-part="turning">
          <circle className="dial-inner" cx={CENTRE.x} cy={CENTRE.y} r={RIM - 26} />
          {ticks.map((azimuth) => {
            const major = azimuth % 30 === 0;
            const from = at(RIM - 4, azimuth);
            const to = at(RIM - (major ? 18 : 12), azimuth);
            return <line key={azimuth} className={major ? 'indicator-tick indicator-tick-major' : 'indicator-tick'} x1={from.x} y1={from.y} x2={to.x} y2={to.y} />;
          })}
          {marks.map((mark) => {
            const point = at(RIM - 34, mark.azimuth);
            return (
              <text
                key={mark.azimuth}
                className={mark.cardinal ? (mark.azimuth === 0 ? 'indicator-text indicator-mark dial-north' : 'indicator-text indicator-mark') : 'indicator-text dial-degrees'}
                x={point.x}
                y={point.y}
                textAnchor="middle"
                dominantBaseline="central"
                transform={`rotate(${String(mark.azimuth)} ${String(point.x)} ${String(point.y)})`}
              >
                {mark.text}
              </text>
            );
          })}
          {band !== null && <path className="indicator-band" d={band} data-band="tolerance" />}
          {target !== null && (
            <line
              className="dial-target-line"
              x1={CENTRE.x}
              y1={CENTRE.y}
              x2={at(RIM - 30, target).x}
              y2={at(RIM - 30, target).y}
              data-mark="target-line"
            />
          )}
          {targetMark !== null && (
            <polygon
              className="dial-target"
              points={targetMark.map((point) => `${String(point.x)},${String(point.y)}`).join(' ')}
              data-mark="target"
              data-angle={svgNumber(target ?? 0)}
            />
          )}
          {arc !== null && <path className="dial-turn" d={arc} data-mark="turn" />}
        </g>
        <polygon className="dial-pointer" points={`${String(CENTRE.x)},2 ${String(CENTRE.x + 12)},26 ${String(CENTRE.x - 12)},26`} />
        <circle className="dial-centre" cx={CENTRE.x} cy={CENTRE.y} r={40} />
        <text className="dial-heading" x={CENTRE.x} y={CENTRE.y - 4} textAnchor="middle" dominantBaseline="central">
          {heading === null ? t('indicators.dial.noHeading') : t('indicators.dial.degrees', { value: whole(heading) })}
        </text>
        <text className={on ? 'dial-state dial-state-on' : 'dial-state'} x={CENTRE.x} y={CENTRE.y + 20} textAnchor="middle" dominantBaseline="central">
          {delta === null ? '' : on ? t('indicators.dial.on') : `${whole(Math.abs(delta))}° ${delta > 0 ? '→' : '←'}`}
        </text>
      </svg>
    </div>
  );
}
