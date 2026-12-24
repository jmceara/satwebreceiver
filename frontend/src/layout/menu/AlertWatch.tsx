// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState, type ReactNode } from 'react';

import { api, socket } from '../../api';
import { ALERTS_CHANGED_EVENT, highestSeverity, type AlertServices } from '../../api/alerts';
import { useCan } from '../../app/permissions';
import { useAlertFeed, useAlertHistory } from '../../modules/alerts/useAlerts';
import { WaitingAlertsContext, type WaitingAlerts } from './menuContext';

const APPLICATION_SERVICES: AlertServices = { api, socket };
/** Unacknowledged active alerts read for the count; more are counted but not all inspected for severity. */
const QUERY = { state: 'active', acknowledged: false, limit: 500 } as const;

function Watcher({ onChange }: { readonly onChange: (value: WaitingAlerts | null) => void }) {
  const history = useAlertHistory(APPLICATION_SERVICES, QUERY);
  const { data, status, reload } = history;
  useAlertFeed(APPLICATION_SERVICES, reload);
  useEffect(() => {
    // An acknowledgment made on the list is not a notice of the channel.
    window.addEventListener(ALERTS_CHANGED_EVENT, reload);
    return () => {
      window.removeEventListener(ALERTS_CHANGED_EVENT, reload);
    };
  }, [reload]);
  useEffect(() => {
    if (data !== null) onChange({ count: data.total, severity: highestSeverity(data.items.map((alert) => alert.severity)), unavailable: false });
    else if (status === 'error') onChange({ count: 0, severity: null, unavailable: true });
  }, [data, status, onChange]);
  return null;
}

/** Reads the waiting alerts once for the bell and the menu. `active` is off with the classic menu, whose indicator reads its own. */
export function AlertWatch({ active, children }: { readonly active: boolean; readonly children: ReactNode }) {
  const allowed = useCan('alerts.view');
  const [value, setValue] = useState<WaitingAlerts | null>(null);
  const on = active && allowed;
  return (
    <WaitingAlertsContext.Provider value={on ? value : null}>
      {on && <Watcher onChange={setValue} />}
      {children}
    </WaitingAlertsContext.Provider>
  );
}
