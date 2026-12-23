// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { ALERTS_CHANNEL, isAlertNotice, type AlertServices, type AlertsQuery } from '../../api/alerts';
import { useRequest } from '../../api/useRequest';

/** A page of the history for `query`; a new query loads again and keeps the page on screen meanwhile. */
export function useAlertHistory(services: Pick<AlertServices, 'api'>, query: AlertsQuery) {
  const key = JSON.stringify(query);
  // The key stands for the query: the callback changes only when the query does.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const stable = useMemo(() => query, [key]);
  const load = useCallback((signal: AbortSignal) => services.api.getAlerts(stable, { signal }), [services.api, stable]);
  return useRequest(load);
}

export interface AlertFeed {
  /** The connection was lost: nothing arrives until it is back. */
  readonly offline: boolean;
  /** The server refused the subscription (no `alerts.view`, or the channel is not available). */
  readonly refused: boolean;
}

/**
 * Follows `alerts.events`: `onNotice` runs for every notice (a record of the evaluation). The
 * notice has no acknowledgment, so a screen reads the history again when one arrives.
 */
export function useAlertFeed(services: Pick<AlertServices, 'socket'>, onNotice: () => void): AlertFeed {
  const [state, setState] = useState<AlertFeed>({ offline: false, refused: false });
  const callback = useRef(onNotice);
  useEffect(() => {
    callback.current = onNotice;
  }, [onNotice]);
  useEffect(() => {
    return services.socket.subscribe(ALERTS_CHANNEL, isAlertNotice, {
      onEvent: () => {
        setState((current) => (current.offline ? { ...current, offline: false } : current));
        callback.current();
      },
      onStale: () => {
        setState((current) => ({ ...current, offline: true }));
      },
      onError: () => {
        setState((current) => ({ ...current, refused: true }));
      },
    });
  }, [services.socket]);
  return state;
}
