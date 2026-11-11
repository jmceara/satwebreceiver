// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

export function CardBody({ className, ...rest }: ComponentPropsWithRef<'div'>) {
  return <div className={cx('card-body', className)} {...rest} />;
}
