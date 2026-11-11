// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { useConnection } from '../../api/connection';
import type { SocketClient } from '../../api/socket';
import type { StateInfo, SystemInfo, SystemStatusData } from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the dashboard needs from the application: the system information and its live status. */
export interface DashboardServices {
  readonly api: Pick<ApiClient, 'getSystemInfo'>;
  readonly socket: Pick<SocketClient, 'subscribeSystemStatus'>;
}

/** How often the displayed uptime advances between updates, in milliseconds. */
export const UPTIME_TICK_MS = 1000;

interface Timed<T> {
  readonly value: T;
  /** Local time (ms) at which the value was received. */
  readonly at: number;
}

export type SystemOverview =
  | { readonly status: 'loading'; readonly reload: () => void }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly info: SystemInfo;
      readonly state: StateInfo;
      /** Whole seconds, advanced from the last value received and the local time elapsed. */
      readonly uptimeSeconds: number;
      /** The real-time values (state, uptime) are not current: the connection was lost. */
      readonly stale: boolean;
      readonly reload: () => void;
    };

/**
 * The data of the general information block: `GET /api/v1/system/info` when the screen opens, the
 * `system.status` channel afterwards. The uptime is the last value received plus the local time
 * elapsed since, corrected at every update; it stops advancing while the data is stale. Nothing
 * here is a default or a sample: until the first answer there is no value.
 */
export function useSystemOverview({ api, socket }: DashboardServices): SystemOverview {
  const load = useCallback(
    async (signal: AbortSignal): Promise<Timed<SystemInfo>> => ({
      value: await api.getSystemInfo({ signal }),
      at: Date.now(),
    }),
    [api],
  );
  const request = useRequest(load);
  const { stale } = useConnection();
  const [live, setLive] = useState<Timed<SystemStatusData> | null>(null);
  const [now, setNow] = useState(() => Date.now());

  useEffect(
    () =>
      socket.subscribeSystemStatus({
        onEvent: (event) => {
          const at = Date.now();
          setLive({ value: event.data, at });
          setNow(at);
        },
      }),
    [socket],
  );

  // The clock stops while the data is stale, so the displayed uptime never runs ahead of what is known.
  useEffect(() => {
    if (stale) return;
    const timer = window.setInterval(() => {
      setNow(Date.now());
    }, UPTIME_TICK_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [stale]);

  const { reload } = request;
  if (request.data === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading', reload };
  }

  const rest = request.data;
  // The newer of the two sources decides the state and the uptime.
  const base =
    live !== null && live.at >= rest.at
      ? { state: live.value.state, uptimeSeconds: live.value.uptimeSeconds, at: live.at }
      : { state: rest.value.state, uptimeSeconds: rest.value.uptimeSeconds, at: rest.at };
  const elapsedSeconds = Math.floor((Math.max(now, base.at) - base.at) / 1000);
  return {
    status: 'ready',
    info: rest.value,
    state: base.state,
    uptimeSeconds: base.uptimeSeconds + elapsedSeconds,
    stale,
    reload,
  };
}
