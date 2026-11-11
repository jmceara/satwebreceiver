// SPDX-License-Identifier: GPL-3.0-or-later

import type { Measurement } from '../api/types';
import { Value } from './Value';

/** Symbols of the units the monitoring uses; a unit not listed is written as it is. */
const UNIT_SYMBOLS: Readonly<Record<string, string>> = {
  percent: '%',
  celsius: '°C',
  text: '',
};

function unitSymbol(unit: string): string | undefined {
  const symbol = UNIT_SYMBOLS[unit] ?? unit;
  return symbol === '' ? undefined : symbol;
}

interface MeasurementValueProps {
  readonly measurement: Pick<Measurement, 'unit' | 'value' | 'provenance'>;
  /** Real-time data that is not current (see `useConnection`). */
  readonly stale?: boolean | undefined;
}

/**
 * A measurement of the monitoring with its provenance: an estimate carries the "estimated" mark, an
 * unavailable value is "—" (never zero), measured and calculated values are plain.
 */
export function MeasurementValue({ measurement, stale }: MeasurementValueProps) {
  const { value, unit, provenance } = measurement;
  return (
    <Value
      value={provenance === 'unavailable' ? null : value}
      unit={unitSymbol(unit)}
      estimated={provenance === 'estimate'}
      stale={stale}
    />
  );
}
