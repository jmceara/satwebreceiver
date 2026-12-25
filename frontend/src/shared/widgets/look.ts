// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

/**
 * How a widget arranges the same data: `story` is the look of style D, `analytics` the one of style B (task 411), with a
 * subtitle under each title, the figures in rows and the comparison with the previous period on each card.
 */
export type DashboardLook = 'story' | 'analytics';

export const DashboardLookContext = createContext<DashboardLook>('story');

export function useDashboardLook(): DashboardLook {
  return useContext(DashboardLookContext);
}
