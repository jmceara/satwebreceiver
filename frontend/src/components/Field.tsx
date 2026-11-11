// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert, Radio, RotateCw } from 'lucide-react';
import { useId, type ReactNode } from 'react';

import { cx } from './cx';
import { Icon } from './Icon';

/** Props the control must receive so the label, help and error are linked to it. */
export interface FieldControlProps {
  readonly id: string;
  readonly 'aria-describedby': string | undefined;
  readonly 'aria-invalid': true | undefined;
  readonly required: true | undefined;
}

interface FieldProps {
  readonly label: string;
  readonly help?: string | undefined;
  /** Error of this field, shown next to it. */
  readonly error?: string | undefined;
  readonly required?: boolean | undefined;
  /** Marks a field that needs a restart or affects the reception in progress. `text` is translated. */
  readonly flag?: { readonly kind: 'restart' | 'reception'; readonly text: string } | undefined;
  /** Spans both columns of the form grid. */
  readonly wide?: boolean | undefined;
  /** Renders the control, for example `(control) => <Input {...control} />`. */
  readonly children: (control: FieldControlProps) => ReactNode;
}

export function Field({ label, help, error, required, flag, wide, children }: FieldProps) {
  const id = useId();
  const helpId = `${id}-help`;
  const errorId = `${id}-error`;
  const describedBy =
    [help !== undefined && helpId, error !== undefined && errorId]
      .filter((part): part is string => part !== false)
      .join(' ') || undefined;
  return (
    <div className={cx('field', error !== undefined && 'has-error', wide === true && 'field-full')}>
      <label className="field-label" htmlFor={id}>
        {label}
        {required === true && (
          <span className="required" aria-hidden="true">
            *
          </span>
        )}
        {flag !== undefined && (
          <span className="label-chip attention" data-flag={flag.kind}>
            <Icon icon={flag.kind === 'restart' ? RotateCw : Radio} />
            {flag.text}
          </span>
        )}
      </label>
      {children({
        id,
        'aria-describedby': describedBy,
        'aria-invalid': error !== undefined ? true : undefined,
        required: required === true ? true : undefined,
      })}
      {help !== undefined && (
        <p className="field-help" id={helpId}>
          {help}
        </p>
      )}
      {error !== undefined && (
        <p className="field-error" id={errorId}>
          <Icon icon={CircleAlert} />
          {error}
        </p>
      )}
    </div>
  );
}
