// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { useI18n } from '../i18n/useI18n';
import { cx } from './cx';
import { Value } from './Value';

export type MeterLevel = 'normal' | 'warning' | 'error';

/** The level of a value against its thresholds: at or above `error`, at or above `warning`, else normal. */
export function meterLevel(
  value: number | null,
  thresholds: { readonly warning: number; readonly error: number } | null | undefined,
): MeterLevel {
  if (value === null || thresholds === null || thresholds === undefined) return 'normal';
  if (value >= thresholds.error) return 'error';
  if (value >= thresholds.warning) return 'warning';
  return 'normal';
}

interface MeterProps {
  /** Already translated name of what is measured. */
  readonly label: string;
  /** The measured value; `null` when it is not available (the bar is empty and the value is "—"). */
  readonly value: number | null;
  /** Start of the scale. */
  readonly min?: number | undefined;
  /** End of the scale. */
  readonly max: number;
  /** Unit symbol written after the value (`%`, `°C`). */
  readonly unit?: string | undefined;
  /** Values from which the meter shows a warning and an error. */
  readonly thresholds?: { readonly warning: number; readonly error: number } | null | undefined;
  /** The value is an estimate, not a measurement. */
  readonly estimated?: boolean | undefined;
  /** Real-time data that is not current. */
  readonly stale?: boolean | undefined;
  /** Extra line under the bar (for example "310 MiB of 1.0 GiB"). */
  readonly detail?: ReactNode;
}

/**
 * A meter for a usage value: label, value with its unit, a bar and, when a threshold is reached, a
 * text mark next to the value. The bar color repeats what the text says (WCAG: color is never the
 * only signal). Exposed as `role="meter"`; an unavailable value has no value to expose, so the bar
 * becomes an image labelled "<label>: No value available".
 */
export function Meter({ label, value, min = 0, max, unit, thresholds, estimated, stale, detail }: MeterProps) {
  const { t, formatNumber } = useI18n();
  const level = meterLevel(value, thresholds);
  const share = value === null ? 0 : Math.min(1, Math.max(0, (value - min) / (max - min)));
  const rounded = value === null ? null : Math.round(value * 10) / 10;
  return (
    <div className={cx('meter', level !== 'normal' && level)}>
      <div className="meter-head">
        <span className="meter-label">{label}</span>
        <span className="meter-value">
          <Value value={rounded} unit={unit} estimated={estimated} stale={stale} />
          {level !== 'normal' && <span className="value-mark meter-mark">{t(`meter.${level}`)}</span>}
        </span>
      </div>
      <div
        className="meter-track"
        {...(rounded === null
          ? // A meter role needs a value: without one the bar is only a picture of "no value".
            { role: 'img', 'aria-label': `${label}: ${t('values.missing')}` }
          : {
              role: 'meter',
              'aria-label': label,
              'aria-valuemin': min,
              'aria-valuemax': max,
              'aria-valuenow': rounded,
              'aria-valuetext': `${formatNumber(rounded)}${unit === undefined ? '' : ` ${unit}`}`,
            })}
      >
        <div className="meter-fill" style={{ width: `${(share * 100).toFixed(1)}%` }} />
      </div>
      {detail !== undefined && <div className="meter-detail">{detail}</div>}
    </div>
  );
}
