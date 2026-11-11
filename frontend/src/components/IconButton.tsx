// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

interface IconButtonProps extends Omit<ComponentPropsWithRef<'button'>, 'aria-label' | 'title'> {
  /** Accessible name and tooltip, already translated. Required: the button has no visible text. */
  readonly label: string;
  readonly tone?: 'edit' | 'danger' | 'success' | 'identity' | undefined;
}

export function IconButton({ label, tone, type = 'button', className, ...rest }: IconButtonProps) {
  return (
    <button
      type={type}
      aria-label={label}
      title={label}
      className={cx('icon-button', tone, className)}
      {...rest}
    />
  );
}
