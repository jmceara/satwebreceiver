// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

interface CardProps extends ComponentPropsWithRef<'section'> {
  /** Removes the shadow, for a card nested in another one. */
  readonly flat?: boolean | undefined;
}

/** Groups content. Compose with `CardHeader`, `CardBody` and `CardFooter`. */
export function Card({ flat, className, ...rest }: CardProps) {
  return <section className={cx('card', flat === true && 'card-flat', className)} {...rest} />;
}
