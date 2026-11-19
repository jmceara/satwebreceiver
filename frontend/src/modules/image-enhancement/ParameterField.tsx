// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ParameterDescriptor, ParameterValue } from '../../api/enhancement';
import { Field, type FieldControlProps } from '../../components/Field';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { Textarea } from '../../components/Textarea';
import { useI18n } from '../../i18n/useI18n';
import { decimalsOf, fromDisplay, toDisplay, type ValueProblem } from './chain';
import type { Names } from './useNames';

export type IntegerDescriptor = Extract<ParameterDescriptor, { type: 'integer' }>;

interface ParameterFieldProps {
  readonly operation: string;
  readonly descriptor: ParameterDescriptor;
  readonly value: ParameterValue | undefined;
  readonly onChange: (value: ParameterValue) => void;
  /** What the descriptor says is wrong with the value, checked in the browser. */
  readonly problem: ValueProblem | null;
  /** What the server said is wrong with it. */
  readonly serverProblem: string | undefined;
  readonly names: Names;
}

interface ScaledProps {
  readonly descriptor: IntegerDescriptor;
  readonly value: number;
  readonly onChange: (value: number) => void;
  readonly label: string;
  readonly control: FieldControlProps;
  /** The text typed is not a number. */
  readonly onDraft: (invalid: boolean) => void;
}

/** A slider and a number box for an integer shown divided by its scale (2000 with a scale of 100 is 20.00 %). */
export function ScaledInteger({ descriptor, value, onChange, label, control, onDraft }: ScaledProps) {
  const { t, formatNumber } = useI18n();
  const { scale, min, max, unit } = descriptor;
  const decimals = decimalsOf(scale);
  const show = (n: number) =>
    formatNumber(toDisplay(n, scale), { minimumFractionDigits: decimals, maximumFractionDigits: decimals, useGrouping: false });
  // The text of the box while the operator types, with the value it stood for: it is shown only while the value is
  // still that one, so a value changed from outside (a reset, a loaded chain) shows as formatted.
  const [draft, setDraft] = useState<{ readonly text: string; readonly value: number } | null>(null);
  const clamped = Math.min(max, Math.max(min, Number.isFinite(value) ? value : min));
  return (
    <div className="enhance-integer">
      <input
        type="range"
        className="enhance-slider"
        min={min}
        max={max}
        step={Math.max(1, Math.round(scale / 10))}
        value={clamped}
        aria-label={t('imageEnhancement.slider', { name: label })}
        onChange={(event) => {
          setDraft(null);
          onDraft(false);
          onChange(Number(event.target.value));
        }}
      />
      <Input
        id={control.id}
        aria-describedby={control['aria-describedby']}
        aria-invalid={control['aria-invalid']}
        className="enhance-number"
        inputMode="decimal"
        value={draft !== null && draft.value === value ? draft.text : show(value)}
        onChange={(event) => {
          const text = event.target.value;
          const next = fromDisplay(text, scale);
          setDraft({ text, value: next ?? value });
          onDraft(next === null);
          if (next !== null) onChange(next);
        }}
        onBlur={() => {
          setDraft(null);
          onDraft(false);
        }}
      />
      {unit !== '' && (
        <span className="enhance-unit" aria-hidden="true">
          {unit}
        </span>
      )}
    </div>
  );
}

/** One parameter of a step, built from its descriptor: an integer, a switch, a choice or a text. */
export function ParameterField({ operation, descriptor, value, onChange, problem, serverProblem, names }: ParameterFieldProps) {
  const { t, formatNumber } = useI18n();
  const [notANumber, setNotANumber] = useState(false);
  const label = names.parameter(operation, descriptor.name);
  const fullLabel = descriptor.type === 'integer' && descriptor.unit !== '' ? `${label} (${descriptor.unit})` : label;
  let error: string | undefined = serverProblem;
  if (error === undefined && notANumber) error = t('imageEnhancement.problem.notANumber');
  if (error === undefined && problem !== null) {
    if (descriptor.type === 'integer' && problem === 'range') {
      const decimals = decimalsOf(descriptor.scale);
      const show = (n: number) =>
        formatNumber(toDisplay(n, descriptor.scale), { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
      error = t('imageEnhancement.problem.range', { min: show(descriptor.min), max: show(descriptor.max) });
    } else if (descriptor.type === 'text' && problem === 'range') {
      error = t('imageEnhancement.problem.tooLong', { max: formatNumber(descriptor.maxLength) });
    } else {
      error = t(problem === 'range' ? 'imageEnhancement.problem.choice' : 'imageEnhancement.problem.type');
    }
  }
  if (descriptor.type === 'boolean') {
    return (
      <div className={error === undefined ? 'field' : 'field has-error'}>
        <Switch
          label={label}
          checked={value === true}
          onChange={(event) => {
            onChange(event.target.checked);
          }}
        />
        {error !== undefined && <p className="field-error">{error}</p>}
      </div>
    );
  }
  if (descriptor.type === 'text') {
    const text = typeof value === 'string' ? value : '';
    return (
      <Field
        label={label}
        error={error}
        help={t('imageEnhancement.tables.used', { used: formatNumber(text.length), max: formatNumber(descriptor.maxLength) })}
      >
        {(control) => (
          <Textarea
            id={control.id}
            aria-describedby={control['aria-describedby']}
            aria-invalid={control['aria-invalid']}
            className="enhance-textarea"
            rows={5}
            spellCheck={false}
            autoCapitalize="off"
            autoComplete="off"
            value={text}
            onChange={(event) => {
              onChange(event.target.value);
            }}
          />
        )}
      </Field>
    );
  }
  return (
    <Field label={fullLabel} error={error}>
      {(control) =>
        descriptor.type === 'integer' ? (
          <ScaledInteger
            descriptor={descriptor}
            value={typeof value === 'number' ? value : descriptor.default}
            onChange={onChange}
            label={label}
            control={control}
            onDraft={setNotANumber}
          />
        ) : (
          <Select
            id={control.id}
            aria-describedby={control['aria-describedby']}
            aria-invalid={control['aria-invalid']}
            value={typeof value === 'string' ? value : ''}
            onChange={(event) => {
              onChange(event.target.value);
            }}
          >
            {typeof value === 'string' && !descriptor.options.includes(value) && <option value={value}>{value}</option>}
            {descriptor.options.map((option) => (
              <option key={option} value={option}>
                {names.choice(operation, descriptor, option)}
              </option>
            ))}
          </Select>
        )
      }
    </Field>
  );
}
