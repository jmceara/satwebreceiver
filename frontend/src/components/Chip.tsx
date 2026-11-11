// SPDX-License-Identifier: GPL-3.0-or-later

import { X } from 'lucide-react';
import type { ComponentPropsWithRef } from 'react';

import type { Tone } from './Badge';
import { cx } from './cx';
import { Icon } from './Icon';

interface ChipProps extends ComponentPropsWithRef<'span'> {
  readonly tone?: Tone | undefined;
  /** Adds a remove button. `label` is its accessible name, already translated. */
  readonly remove?: { readonly label: string; readonly onRemove: () => void } | undefined;
}

export function Chip({ tone, remove, className, children, ...rest }: ChipProps) {
  return (
    <span className={cx('chip', tone, className)} {...rest}>
      {children}
      {remove !== undefined && (
        <button
          type="button"
          className="chip-remove"
          aria-label={remove.label}
          title={remove.label}
          onClick={remove.onRemove}
        >
          <Icon icon={X} />
        </button>
      )}
    </span>
  );
}
