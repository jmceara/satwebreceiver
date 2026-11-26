// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';
import { svgNumber } from './indicatorGeometry';

const LEFT = 14;
const RIGHT = 286;
const RAIL_Y = 34;

interface TiltLevelProps {
  /** The tilt of the antenna now, degrees above the horizon; `null` when no tilt is read. */
  readonly tiltDeg: number | null;
  /** The elevation to point at, degrees; `null` when there is no target. */
  readonly targetDeg: number | null;
  /** Half of the tolerance in degrees. */
  readonly toleranceDeg: number;
}

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));
const place = (degrees: number) => LEFT + (clamp(degrees, 0, 90) / 90) * (RIGHT - LEFT);

/**
 * The tilt level of the full-screen Point mode: a horizontal rail from the horizon (0°) to the zenith (90°), the
 * tolerance as a band around the target, the target as a thin tick and the tilt of the antenna as a thick marker. The
 * marker and the tick differ by shape, and the state is written beside the level by the view, so colour is not the key.
 */
export function TiltLevel({ tiltDeg, targetDeg, toleranceDeg }: TiltLevelProps) {
  const { t, formatNumber } = useI18n();
  const whole = (value: number) => formatNumber(Math.round(value), { maximumFractionDigits: 0 });
  const on = tiltDeg !== null && targetDeg !== null && Math.abs(targetDeg - tiltDeg) <= toleranceDeg;
  const label = [
    tiltDeg === null ? t('indicators.tilt.ariaNone') : t('indicators.tilt.ariaTilt', { value: whole(tiltDeg) }),
    targetDeg === null ? t('indicators.tilt.ariaNoTarget') : t('indicators.tilt.ariaTarget', { value: whole(targetDeg) }),
  ].join(' ');
  const bandFrom = targetDeg === null ? 0 : place(targetDeg - toleranceDeg);
  const bandTo = targetDeg === null ? 0 : place(targetDeg + toleranceDeg);
  return (
    <div className="indicator indicator-level">
      <svg className="indicator-svg" viewBox="0 0 300 64" role="img" aria-label={label} focusable="false" data-tilt={tiltDeg === null ? '' : svgNumber(clamp(tiltDeg, 0, 90))}>
        <line className="level-rail" x1={LEFT} y1={RAIL_Y} x2={RIGHT} y2={RAIL_Y} />
        {[0, 30, 60, 90].map((angle) => (
          <line key={angle} className="level-tick" x1={place(angle)} y1={RAIL_Y - 6} x2={place(angle)} y2={RAIL_Y + 6} />
        ))}
        {targetDeg !== null && toleranceDeg > 0 && (
          <rect className="level-band" x={bandFrom} y={RAIL_Y - 12} width={Math.max(0, bandTo - bandFrom)} height={24} rx={4} data-band="tolerance" />
        )}
        {targetDeg !== null && <line className="level-target" x1={place(targetDeg)} y1={RAIL_Y - 18} x2={place(targetDeg)} y2={RAIL_Y + 18} data-mark="target" data-angle={svgNumber(clamp(targetDeg, 0, 90))} />}
        {tiltDeg !== null && (
          <rect className={on ? 'level-marker level-marker-on' : 'level-marker'} x={place(tiltDeg) - 4} y={RAIL_Y - 14} width={8} height={28} rx={2} data-needle="tilt" />
        )}
        <text className="indicator-text indicator-text-muted indicator-text-small" x={LEFT} y={60} textAnchor="start">
          {t('antennaAlignment.fieldView.pointView.levelMin')}
        </text>
        <text className="indicator-text indicator-text-muted indicator-text-small" x={RIGHT} y={60} textAnchor="end">
          {t('antennaAlignment.fieldView.pointView.levelMax')}
        </text>
      </svg>
    </div>
  );
}
