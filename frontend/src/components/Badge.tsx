// SPDX-License-Identifier: GPL-3.0-or-later

import type { ComponentPropsWithRef } from 'react';

import { cx } from './cx';

export type Tone = 'info' | 'success' | 'attention' | 'identity' | 'error';

interface BadgeProps extends ComponentPropsWithRef<'span'> {
  /** Semantic role; omit for a neutral badge. The text always says the state, not only the color. */
  readonly tone?: Tone | undefined;
  /** The leading dot is on by default. */
  readonly dot?: boolean | undefined;
}

export function Badge({ tone, dot = true, className, ...rest }: BadgeProps) {
  return <span className={cx('badge', tone, !dot && 'no-dot', className)} {...rest} />;
}
