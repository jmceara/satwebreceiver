// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

export function Input({ className, ...rest }: ComponentPropsWithRef<'input'>) {
  return <input className={cx('input', className)} {...rest} />;
}
