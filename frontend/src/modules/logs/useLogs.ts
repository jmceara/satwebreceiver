// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isLogBatch } from '../../api/guards';
import { logsSubscriptionParams } from '../../api/logs';
import type { SocketClient } from '../../api/socket';
import { LOGS_CHANNEL, type LogEntry, type LogsFilter, type LogsQuery } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { prepend } from './logsModel';

/** What the screen needs from the application. */
export interface LogServices {
  readonly api: Pick<ApiClient, 'getLogs'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/** A page of the history for `query`; a new query loads again and keeps the page on screen meanwhile. */
export function useLogHistory(services: Pick<LogServices, 'api'>, query: LogsQuery) {
  const key = JSON.stringify(query);
  // The key stands for the query: the callback changes only when the query does.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const stable = useMemo(() => query, [key]);
  const load = useCallback((signal: AbortSignal) => services.api.getLogs(stable, { signal }), [services.api, stable]);
  return useRequest(load);
}

export interface LiveLogs {
  /** The entries on screen, newest first. */
  readonly entries: readonly LogEntry[];
  /** Entries the server could not carry to this screen since it was opened. */
  readonly skipped: number;
  /** Messages the server dropped for this client because it did not read fast enough. */
  readonly droppedMessages: number;
  /** Entries that arrived while the view was paused and are not on screen. */
  readonly missedWhilePaused: number;
  /** Whether the connection was lost: nothing arrives until it is back. */
  readonly offline: boolean;
  /** The server refused the subscription. */
  readonly refused: boolean;
  readonly clear: () => void;
}

/** What one subscription has gathered; a new subscription (another filter) starts from nothing. */
interface Gathered {
  readonly key: string;
  readonly entries: readonly LogEntry[];
  readonly skipped: number;
  readonly droppedMessages: number;
  readonly missedWhilePaused: number;
  readonly offline: boolean;
  readonly refused: boolean;
}

const nothing = (key: string): Gathered => ({
  key,
  entries: [],
  skipped: 0,
  droppedMessages: 0,
  missedWhilePaused: 0,
  offline: false,
  refused: false,
});

/**
 * The live stream under a filter. A new filter asks the server for a new subscription, and the
 * screen starts empty: what was written before the subscription is in the history.
 */
export function useLiveLogs(services: Pick<LogServices, 'socket'>, filter: LogsFilter, paused: boolean): LiveLogs {
  const key = JSON.stringify(logsSubscriptionParams(filter));
  const [gathered, setGathered] = useState<Gathered>(() => nothing(key));
  const pausedRef = useRef(paused);
  useEffect(() => {
    pausedRef.current = paused;
  }, [paused]);

  useEffect(() => {
    const update = (change: (current: Gathered) => Gathered) => {
      setGathered((current) => change(current.key === key ? current : nothing(key)));
    };
    return services.socket.subscribe(
      LOGS_CHANNEL,
      isLogBatch,
      {
        onEvent: (event) => {
          update((current) => ({
            ...current,
            offline: false,
            skipped: current.skipped + event.data.skipped,
            droppedMessages: current.droppedMessages + event.dropped,
            ...(pausedRef.current
              ? { missedWhilePaused: current.missedWhilePaused + event.data.entries.length }
              : { entries: prepend(current.entries, event.data.entries) }),
          }));
        },
        onStale: () => {
          update((current) => ({ ...current, offline: true }));
        },
        onError: () => {
          update((current) => ({ ...current, refused: true }));
        },
      },
      JSON.parse(key) as Record<string, unknown>,
    );
  }, [services.socket, key]);

  const clear = useCallback(() => {
    setGathered((current) => ({ ...current, entries: [], missedWhilePaused: 0 }));
  }, []);
  const now = gathered.key === key ? gathered : nothing(key);
  return { ...now, clear };
}
