// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { panelId, tabId } from './Tabs';

interface TabPanelProps {
  readonly idPrefix: string;
  readonly id: string;
  readonly selected: boolean;
  readonly children: ReactNode;
}

/** Content of one tab; hidden (not removed) while another tab is selected. */
export function TabPanel({ idPrefix, id, selected, children }: TabPanelProps) {
  return (
    <div
      className="tab-panel"
      role="tabpanel"
      id={panelId(idPrefix, id)}
      aria-labelledby={tabId(idPrefix, id)}
      hidden={!selected}
      tabIndex={0}
    >
      {children}
    </div>
  );
}
