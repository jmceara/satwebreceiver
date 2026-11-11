// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

/** Two columns, one below 560 px. */
export function FormGrid({ className, ...rest }: ComponentPropsWithRef<'div'>) {
  return <div className={cx('form-grid', className)} {...rest} />;
}
