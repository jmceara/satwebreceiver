// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

export type ButtonVariant =
  | 'primary'
  | 'secondary'
  | 'ghost'
  | 'success'
  | 'danger'
  | 'danger-solid'
  | 'outline';

interface ButtonProps extends ComponentPropsWithRef<'button'> {
  /** One `primary` per context. A destructive action uses `danger` and goes through confirmation. */
  readonly variant?: ButtonVariant | undefined;
  readonly size?: 'small' | 'large' | undefined;
  readonly block?: boolean | undefined;
}

export function Button({
  variant = 'secondary',
  size,
  block,
  type = 'button',
  className,
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cx(
        'button',
        `button-${variant}`,
        size !== undefined && `button-${size}`,
        block === true && 'button-block',
        className,
      )}
      {...rest}
    />
  );
}
