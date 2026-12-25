// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

/**
 * How a widget arranges the same data: `story` is the look of style D, `analytics` the one of style B (task 411), with a
 * subtitle under each title, the figures in rows and the comparison with the previous period on each card; `mission` the one of style A
 * (task 412): dense boxes, two plots over one axis of times, and a cursor and a zoom shared by every chart; `chain` the one of style C
 * (task 414): the signal chain first, cards that open their measurement in one history chart, dials and bars.
 */
export type DashboardLook = 'story' | 'analytics' | 'mission' | 'chain';

export const DashboardLookContext = createContext<DashboardLook>('story');

export function useDashboardLook(): DashboardLook {
  return useContext(DashboardLookContext);
}
