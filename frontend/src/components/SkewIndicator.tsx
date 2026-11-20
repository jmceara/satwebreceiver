// SPDX-License-Identifier: GPL-3.0-or-later

import type { PointingPolarization, PointingSkewState } from '../api/types';
import { useI18n } from '../i18n/useI18n';
import { Badge } from './Badge';
import { svgNumber, type Point } from './indicatorGeometry';

const CENTRE: Point = { x: 60, y: 60 };
const DISH_RADIUS = 48;
const ARC_RADIUS = 32;

interface SkewIndicatorProps {
  readonly state: PointingSkewState;
  /** Why the skew is not applicable or not available (`notGeostationary`, `circularPolarization`, `atZenith`). */
  readonly reason: string | null;
  /** The skew in degrees, in (-90, 90]; positive is counter-clockwise seen from behind the dish. `null` unless `state` is `available`. */
  readonly deg: number | null;
  /** The polarization the satellite is stated to transmit with; `null` when it is not stated. */
  readonly polarization: PointingPolarization | null;
}

const REASONS = ['notGeostationary', 'circularPolarization', 'atZenith'] as const;
type Reason = (typeof REASONS)[number];
const isReason = (value: string | null): value is Reason => REASONS.some((reason) => reason === value);

/**
 * The rotation of the feed around the axis of the dish. The picture is the dish seen from behind,
 * looking at the satellite: a dashed vertical line is the local vertical, the thick bar is the feed
 * and an arc joins them. The sign convention is written next to it. When the skew is not applicable
 * or not available there is no number and no picture of one, only the state and its reason.
 */
export function SkewIndicator({ state, reason, deg, polarization }: SkewIndicatorProps) {
  const { t, formatNumber } = useI18n();
  if (state !== 'available' || deg === null) {
    const stateText = t(state === 'unavailable' ? 'indicators.skew.unavailable' : 'indicators.skew.notApplicable');
    return (
      <div className="indicator indicator-skew" data-state={state}>
        <p className="indicator-skew-state">
          <Badge>{stateText}</Badge>{' '}
          {isReason(reason) && <span>{t(`indicators.skew.reasons.${reason}`)}</span>}
        </p>
      </div>
    );
  }
  const value = formatNumber(deg, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const direction = deg === 0 ? 'zero' : deg > 0 ? 'ccw' : 'cw';
  const label = t('indicators.skew.aria', { value, direction: t(`indicators.skew.directions.${direction}`) });
  // SVG rotates clockwise for a positive angle: a positive (counter-clockwise) skew is a negative SVG angle.
  const screen = -deg;
  const radians = (screen * Math.PI) / 180;
  const arcEnd = { x: svgNumber(CENTRE.x + ARC_RADIUS * Math.sin(radians)), y: svgNumber(CENTRE.y - ARC_RADIUS * Math.cos(radians)) };
  const arcStart = { x: CENTRE.x, y: CENTRE.y - ARC_RADIUS };
  const arc = `M ${String(arcStart.x)} ${String(arcStart.y)} A ${String(ARC_RADIUS)} ${String(ARC_RADIUS)} 0 0 ${screen < 0 ? '0' : '1'} ${String(arcEnd.x)} ${String(arcEnd.y)}`;
  return (
    <div className="indicator indicator-skew" data-state="available">
      <svg className="indicator-svg indicator-svg-small" viewBox="0 0 120 120" role="img" aria-label={label} focusable="false">
        <circle className="indicator-dial" cx={CENTRE.x} cy={CENTRE.y} r={DISH_RADIUS} />
        <line className="indicator-reference" x1={CENTRE.x} y1={CENTRE.y - DISH_RADIUS - 6} x2={CENTRE.x} y2={CENTRE.y + DISH_RADIUS + 6} />
        {deg !== 0 && <path className="indicator-arc" d={arc} data-arc="skew" />}
        <g transform={`rotate(${String(svgNumber(screen))} ${String(CENTRE.x)} ${String(CENTRE.y)})`} data-feed="skew" data-angle={svgNumber(deg)}>
          <line className="indicator-feed" x1={CENTRE.x} y1={CENTRE.y - 40} x2={CENTRE.x} y2={CENTRE.y + 40} />
          <circle className="indicator-feed-end" cx={CENTRE.x} cy={CENTRE.y - 40} r={4} />
        </g>
        <circle className="indicator-hub" cx={CENTRE.x} cy={CENTRE.y} r={4} />
      </svg>
      <p className="indicator-value" data-testid="skew-value">
        {t('indicators.skew.value', { value })}
      </p>
      <p className="indicator-note">{t('indicators.skew.convention')}</p>
      <p className="indicator-note">
        {polarization === null
          ? t('indicators.skew.polarizationNone')
          : t('indicators.skew.polarization', { value: t(`indicators.skew.polarizations.${polarization}`) })}
      </p>
    </div>
  );
}
