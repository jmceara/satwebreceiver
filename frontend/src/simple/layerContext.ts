// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

/** What the frame gives to its screens: the place of a sheet over everything, and the short notice after an action. */
export interface SimpleLayer {
  /** The element the sheets are drawn in; `null` until the frame is on the page. */
  readonly host: HTMLElement | null;
  /** The page behind an open sheet takes no focus and no click; `opener` is what gets the focus back. */
  readonly cover: (opener: HTMLElement | null) => void;
  readonly uncover: () => void;
  readonly say: (text: string) => void;
}

export const SimpleLayerContext = createContext<SimpleLayer | null>(null);

export function useSimpleLayer(): SimpleLayer {
  const value = useContext(SimpleLayerContext);
  if (value === null) throw new Error('useSimpleLayer must be used inside the frame of the Simple mode');
  return value;
}
