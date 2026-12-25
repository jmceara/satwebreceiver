// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { PageRange, WidgetOptions } from './types';

/** What a widget may ask of the page that holds it (task 409: *All metrics* pins a measurement as a number card). */
export interface PageActions {
  /** Measurements that already have a number card on this page. */
  readonly pinnedSeries: ReadonlySet<string>;
  /** Adds a number card of the measurement at the bottom of the page and saves the layout of the person. */
  readonly pinSeries: (series: string) => void;
  /** Takes the number card of the measurement off the page and saves the layout. */
  readonly unpinSeries: (series: string) => void;
  /**
   * Saves choices a widget made in its own controls (the type of a chart, the series switched off in a legend): the given keys
   * replace the same keys of the options of the instance, the others stay. Not offered in edit mode, which has its own draft.
   */
  readonly saveOptions: (id: string, patch: WidgetOptions) => void;
  /** Saves the range of the dashboard; every chart and card of every page follows it. */
  readonly setRange: (range: PageRange) => void;
  /** Saves whether the charts draw the previous period too. */
  readonly setCompare: (compare: boolean) => void;
}

export const PageActionsContext = createContext<PageActions | null>(null);

/** The actions of the page; `null` outside the engine (the widget then offers no pin). */
export function usePageActions(): PageActions | null {
  return useContext(PageActionsContext);
}
