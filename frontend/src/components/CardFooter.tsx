// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

export function CardFooter({ className, ...rest }: ComponentPropsWithRef<'footer'>) {
  return <footer className={cx('card-footer', className)} {...rest} />;
}
