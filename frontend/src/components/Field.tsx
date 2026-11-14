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
  /**
   * The control is a group of controls (a list or a table of rows): the field is a `fieldset`
   * whose `legend` names the group, and the help is linked to the group.
   */
  readonly group?: boolean | undefined;
  /** Renders the control, for example `(control) => <Input {...control} />`. */
  readonly children: (control: FieldControlProps) => ReactNode;
}

export function Field({ label, help, error, required, flag, wide, group, children }: FieldProps) {
  const id = useId();
  const helpId = `${id}-help`;
  const errorId = `${id}-error`;
  const describedBy =
    [help !== undefined && helpId, error !== undefined && errorId]
      .filter((part): part is string => part !== false)
      .join(' ') || undefined;
  const labelContent = (
    <>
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
    </>
  );
  const className = cx('field', error !== undefined && 'has-error', wide === true && 'field-full');
  const body = (
    <>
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
    </>
  );
  return group === true ? (
    <fieldset className={className} aria-describedby={describedBy}>
      <legend className="field-label">{labelContent}</legend>
      {body}
    </fieldset>
  ) : (
    <div className={className}>
      <label className="field-label" htmlFor={id}>
        {labelContent}
      </label>
      {body}
    </div>
  );
}
