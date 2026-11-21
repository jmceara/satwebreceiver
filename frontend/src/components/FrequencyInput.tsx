// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import { Input } from './Input';
import { Select } from './Select';

/** Units a frequency is entered in, with the hertz of one unit. */
export const FREQUENCY_UNITS = { MHz: 1_000_000, kHz: 1_000 } as const;

export type FrequencyUnit = keyof typeof FREQUENCY_UNITS;

/** Decimal places that still give a whole number of hertz in each unit. */
const DECIMALS: Readonly<Record<FrequencyUnit, number>> = { MHz: 6, kHz: 3 };

/** The unit a frequency is shown in at first: megahertz from 1 MHz, kilohertz below. */
export function preferredUnit(hertz: number | null): FrequencyUnit {
  return hertz !== null && hertz < FREQUENCY_UNITS.MHz ? 'kHz' : 'MHz';
}

/**
 * The whole number of hertz written in `text` in `unit`, or `null` when the text is not a positive
 * decimal number with at most the decimals of the unit. `.` and `,` are both accepted as the
 * decimal separator; no grouping separator is accepted. Exact: no floating-point rounding.
 */
export function parseFrequency(text: string, unit: FrequencyUnit): number | null {
  const match = /^(\d+)(?:[.,](\d*))?$/.exec(text.trim());
  if (match === null) return null;
  const whole = match[1] ?? '';
  const fraction = match[2] ?? '';
  const decimals = DECIMALS[unit];
  if (fraction.length > decimals) return null;
  const hertz = Number(whole) * FREQUENCY_UNITS[unit] + Number(fraction.padEnd(decimals, '0'));
  return Number.isSafeInteger(hertz) ? hertz : null;
}

/** A whole number of hertz written in `unit`, without trailing zeros. */
export function formatFrequency(hertz: number, unit: FrequencyUnit, separator: '.' | ',' = '.'): string {
  const size = FREQUENCY_UNITS[unit];
  const whole = Math.floor(hertz / size);
  const fraction = String(hertz % size)
    .padStart(DECIMALS[unit], '0')
    .replace(/0+$/, '');
  return fraction === '' ? String(whole) : `${String(whole)}${separator}${fraction}`;
}

export interface FrequencyInputProps {
  readonly id?: string | undefined;
  readonly 'aria-label'?: string | undefined;
  readonly 'aria-describedby'?: string | undefined;
  readonly 'aria-invalid'?: true | undefined;
  /** The frequency in hertz; `null` while the text is empty or not a frequency. */
  readonly value: number | null;
  readonly onChange: (hertz: number | null) => void;
  /** Accessible name of the unit select, translated. */
  readonly unitLabel: string;
  /** Decimal separator used to show a value (both are accepted when typing). */
  readonly decimalSeparator?: '.' | ',' | undefined;
  /** Shows the frequency without letting it change. */
  readonly disabled?: boolean | undefined;
}

/**
 * A frequency typed in megahertz or kilohertz, with a unit select, and given to the caller as a
 * whole number of hertz. Changing the unit keeps the frequency and rewrites the text. A value set
 * by the caller (a reset, for example) replaces the text.
 */
export function FrequencyInput({
  id,
  'aria-label': label,
  'aria-describedby': describedBy,
  'aria-invalid': invalid,
  value,
  onChange,
  unitLabel,
  decimalSeparator = '.',
  disabled,
}: FrequencyInputProps) {
  const [unit, setUnit] = useState<FrequencyUnit>(() => preferredUnit(value));
  const [text, setText] = useState(() => (value === null ? '' : formatFrequency(value, unit, decimalSeparator)));
  const [shown, setShown] = useState(value);
  // A value from the caller that the text does not stand for replaces the text.
  if (value !== shown) {
    setShown(value);
    if (value !== parseFrequency(text, unit)) setText(value === null ? '' : formatFrequency(value, unit, decimalSeparator));
  }

  return (
    <div className="frequency-input">
      <Input
        id={id}
        type="text"
        inputMode="decimal"
        aria-label={label}
        aria-describedby={describedBy}
        aria-invalid={invalid}
        disabled={disabled}
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          onChange(parseFrequency(event.target.value, unit));
        }}
      />
      <Select
        aria-label={unitLabel}
        disabled={disabled}
        value={unit}
        onChange={(event) => {
          const next = event.target.value as FrequencyUnit;
          setUnit(next);
          const hertz = parseFrequency(text, unit);
          if (hertz !== null) {
            setText(formatFrequency(hertz, next, decimalSeparator));
          } else {
            onChange(parseFrequency(text, next));
          }
        }}
      >
        {(Object.keys(FREQUENCY_UNITS) as FrequencyUnit[]).map((name) => (
          <option key={name} value={name}>
            {name}
          </option>
        ))}
      </Select>
    </div>
  );
}
