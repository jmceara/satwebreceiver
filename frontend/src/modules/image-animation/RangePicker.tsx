// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';

import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import {
  type AnimationParams,
  parseCustomTime,
  RANGES,
  type RangeId,
  type RangeResult,
  toApiTime,
} from './series';

/** The part of the animation the picker changes. */
export type RangeChoice = Pick<AnimationParams, 'range' | 'from' | 'to'>;

interface RangePickerProps {
  readonly value: RangeChoice;
  /** What is wrong with a custom range, when something is. */
  readonly problem: Extract<RangeResult, { ok: false }>['reason'] | null;
  readonly onChange: (choice: RangeChoice) => void;
}

const DAY = 24 * 3_600_000;

/** `2026-11-16T10:30:00Z` as the value of a `datetime-local` input (`2026-11-16T10:30`). */
function inputValue(time: string | null): string {
  return parseCustomTime(time) === null || time === null ? '' : time.slice(0, 16);
}

/** The value of a `datetime-local` input as a time of the address; `null` when the input is empty. */
function addressTime(value: string): string | null {
  return value === '' ? null : `${value}:00Z`;
}

/**
 * The range of the animation: today in UTC or in the local time, the last 3, 6, 12 or 24 hours, or a
 * custom day or interval. Custom times are UTC, the clock the images are named in; "today" runs from
 * 00:00 in the chosen clock to now. A range is at most seven days.
 */
export function RangePicker({ value, problem, onChange }: RangePickerProps) {
  const { t } = useI18n();
  const id = useId();
  const select = (range: RangeId) => {
    if (range !== 'custom') {
      onChange({ range, from: null, to: null });
      return;
    }
    // A custom range starts as the current UTC day, which the person then edits.
    const start = new Date(Math.floor(Date.now() / DAY) * DAY);
    onChange({
      range,
      from: value.from ?? toApiTime(start),
      to: value.to ?? toApiTime(new Date(start.getTime() + DAY)),
    });
  };
  const day = parseCustomTime(value.from)?.toISOString().slice(0, 10) ?? '';
  return (
    <div className="animation-range">
      <div className="animation-option">
        <label htmlFor={`${id}-range`}>{t('imageAnimation.range')}</label>
        <Select
          id={`${id}-range`}
          value={value.range}
          onChange={(event) => {
            const next = RANGES.find((candidate) => candidate === event.target.value);
            if (next !== undefined) select(next);
          }}
        >
          {RANGES.map((range) => (
            <option key={range} value={range}>
              {t(`imageAnimation.ranges.${range}`)}
            </option>
          ))}
        </Select>
      </div>
      {value.range === 'custom' && (
        <>
          <div className="animation-option">
            <label htmlFor={`${id}-day`}>{t('imageAnimation.day')}</label>
            <Input
              id={`${id}-day`}
              type="date"
              value={day}
              onChange={(event) => {
                const picked = event.target.value;
                if (picked === '') return;
                const start = Date.parse(`${picked}T00:00:00Z`);
                if (Number.isNaN(start)) return;
                onChange({
                  range: 'custom',
                  from: toApiTime(new Date(start)),
                  to: toApiTime(new Date(start + DAY)),
                });
              }}
            />
          </div>
          <div className="animation-option">
            <label htmlFor={`${id}-from`}>{t('imageAnimation.from')}</label>
            <Input
              id={`${id}-from`}
              type="datetime-local"
              value={inputValue(value.from)}
              aria-invalid={problem !== null}
              onChange={(event) => {
                onChange({ range: 'custom', from: addressTime(event.target.value), to: value.to });
              }}
            />
          </div>
          <div className="animation-option">
            <label htmlFor={`${id}-to`}>{t('imageAnimation.to')}</label>
            <Input
              id={`${id}-to`}
              type="datetime-local"
              value={inputValue(value.to)}
              aria-invalid={problem !== null}
              onChange={(event) => {
                onChange({ range: 'custom', from: value.from, to: addressTime(event.target.value) });
              }}
            />
          </div>
          {problem !== null && (
            <p className="field-error animation-range-error" role="alert">
              {t(`imageAnimation.rangeProblem.${problem}`)}
            </p>
          )}
        </>
      )}
    </div>
  );
}
