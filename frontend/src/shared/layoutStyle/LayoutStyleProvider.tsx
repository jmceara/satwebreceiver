// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { LayoutStyleContext } from './context';
import type { LayoutStyleChoice } from './layoutStyle';
import { useLayoutStyleState } from './useLayoutStyle';

/** Holds the layout style choice for the whole application; read once from the browser on mount. */
export function LayoutStyleProvider({
  children,
  initialChoice,
}: {
  readonly children: ReactNode;
  /** Tests start with a given choice without reading the browser storage. */
  readonly initialChoice?: LayoutStyleChoice | undefined;
}) {
  const value = useLayoutStyleState(initialChoice);
  return <LayoutStyleContext.Provider value={value}>{children}</LayoutStyleContext.Provider>;
}
