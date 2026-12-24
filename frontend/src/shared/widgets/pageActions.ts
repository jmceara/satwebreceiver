// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

/** What a widget may ask of the page that holds it (task 409: *All metrics* pins a measurement as a number card). */
export interface PageActions {
  /** Measurements that already have a number card on this page. */
  readonly pinnedSeries: ReadonlySet<string>;
  /** Adds a number card of the measurement at the bottom of the page and saves the layout of the person. */
  readonly pinSeries: (series: string) => void;
  /** Takes the number card of the measurement off the page and saves the layout. */
  readonly unpinSeries: (series: string) => void;
}

export const PageActionsContext = createContext<PageActions | null>(null);

/** The actions of the page; `null` outside the engine (the widget then offers no pin). */
export function usePageActions(): PageActions | null {
  return useContext(PageActionsContext);
}
