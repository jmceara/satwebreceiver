// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';
import { cx } from './cx';

/** Placeholder of a value that is not available. Never zero. */
export const MISSING_VALUE = '—';

/** The mark that says a real-time value is outdated. */
export function StaleMark() {
  const { t } = useI18n();
  return <span className="value-mark">{t('values.stale')}</span>;
}

interface ValueProps {
  /** Text, or a number that is formatted for the language; `null` or `undefined` means not available. */
  readonly value: string | number | null | undefined;
  /** Explicit unit of an operational value (`MHz`, `dB`); symbols, not translated. */
  readonly unit?: string | undefined;
  /** The value is an estimate, not a measurement. */
  readonly estimated?: boolean | undefined;
  /** The value is demonstration data. */
  readonly demo?: boolean | undefined;
  /** Real-time data that is not current (see `useConnection`). */
  readonly stale?: boolean | undefined;
}

/**
 * Presents an operational value: mono font, the unit written out, "—" when it is missing (a missing
 * value is never zero), and visible marks for estimated, demonstration and outdated values.
 */
export function Value({ value, unit, estimated, demo, stale }: ValueProps) {
  const { t, formatNumber } = useI18n();
  const missing = value === null || value === undefined;
  const text = typeof value === 'number' ? formatNumber(value) : value;
  return (
    <span className={cx('value', stale === true && 'stale')}>
      {missing ? (
        <span className="value-missing" role="img" aria-label={t('values.missing')}>
          {MISSING_VALUE}
        </span>
      ) : (
        <span className="value-number">
          {text}
          {unit !== undefined && <span className="value-unit"> {unit}</span>}
        </span>
      )}
      {!missing && estimated === true && <span className="value-mark">{t('values.estimated')}</span>}
      {!missing && demo === true && <span className="value-mark">{t('values.demo')}</span>}
      {stale === true && <StaleMark />}
    </span>
  );
}
