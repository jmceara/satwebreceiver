// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert } from 'lucide-react';
import { useId, type ComponentPropsWithRef } from 'react';

import { Icon } from './Icon';

interface SwitchProps extends Omit<ComponentPropsWithRef<'input'>, 'type' | 'children'> {
  readonly label: string;
  readonly help?: string | undefined;
  /** Error of this option, shown under it and linked to the control. */
  readonly error?: string | undefined;
}

/** Boolean control: a native checkbox with `role="switch"`, so keyboard and label come from the browser. */
export function Switch({ label, help, error, ...rest }: SwitchProps) {
  const id = useId();
  const labelId = `${id}-label`;
  const helpId = `${id}-help`;
  const errorId = `${id}-error`;
  const describedBy =
    [help !== undefined && helpId, error !== undefined && errorId]
      .filter((part): part is string => part !== false)
      .join(' ') || undefined;
  // Always a fragment, so the control is not replaced (and keeps the focus) when the error comes or goes.
  return (
    <>
      <label className="switch">
        <input
          type="checkbox"
          role="switch"
          aria-labelledby={labelId}
          aria-describedby={describedBy}
          aria-invalid={error !== undefined ? true : undefined}
          {...rest}
        />
        <span className="switch-track" aria-hidden="true">
          <span className="switch-knob" />
        </span>
        <span className="switch-text">
          <span className="switch-label" id={labelId}>
            {label}
          </span>
          {help !== undefined && (
            <span className="switch-help" id={helpId}>
              {help}
            </span>
          )}
        </span>
      </label>
      {error !== undefined && (
        <p className="field-error" id={errorId}>
          <Icon icon={CircleAlert} />
          {error}
        </p>
      )}
    </>
  );
}
