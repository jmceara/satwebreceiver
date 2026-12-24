// SPDX-License-Identifier: GPL-3.0-or-later

import { cx } from '../components/cx';
import type { ProductLook } from './naming';

/** The colours a kind of product is drawn in, as a small ramp beside its name. Decorative: the name says what it is. */
export function ProductRamp({ look, className }: { readonly look: ProductLook; readonly className?: string }) {
  return <span className={cx('pg-ramp', className)} data-look={look} aria-hidden="true" />;
}
