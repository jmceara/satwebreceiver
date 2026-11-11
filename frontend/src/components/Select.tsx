// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

export function Select({ className, ...rest }: ComponentPropsWithRef<'select'>) {
  return <select className={cx('input', className)} {...rest} />;
}
