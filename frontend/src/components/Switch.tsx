// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, type ComponentPropsWithRef } from 'react';

interface SwitchProps extends Omit<ComponentPropsWithRef<'input'>, 'type' | 'children'> {
  readonly label: string;
  readonly help?: string | undefined;
}

/** Boolean control: a native checkbox with `role="switch"`, so keyboard and label come from the browser. */
export function Switch({ label, help, ...rest }: SwitchProps) {
  const id = useId();
  const labelId = `${id}-label`;
  const helpId = `${id}-help`;
  return (
    <label className="switch">
      <input
        type="checkbox"
        role="switch"
        aria-labelledby={labelId}
        aria-describedby={help !== undefined ? helpId : undefined}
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
  );
}
