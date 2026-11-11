// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { useConnection } from '../../api/connection';
import type { SocketClient } from '../../api/socket';
import type { Measurement, MonitorSnapshot } from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the monitoring store needs from the application. */
export interface MonitorServices {
  readonly api: Pick<ApiClient, 'getMonitorSnapshot'>;
  readonly socket: Pick<SocketClient, 'subscribeMonitor'>;
}

export type MonitorState =
  | { readonly status: 'loading'; readonly reload: () => void }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly snapshot: MonitorSnapshot;
      /** The measurement with this name; `undefined` when no source provides it. */
      readonly measurement: (name: string) => Measurement | undefined;
      /** The values are not current: the connection was lost. */
      readonly stale: boolean;
      readonly reload: () => void;
    };

/**
 * The monitoring store: `GET /api/v1/monitor/snapshot` when the screen opens, the `monitor.snapshot`
 * channel afterwards. The snapshot with the higher sequence wins, so a late REST answer never
 * replaces a newer pushed one. Nothing here is a default or a sample.
 */
export function useMonitor({ api, socket }: MonitorServices): MonitorState {
  const load = useCallback(
    (signal: AbortSignal): Promise<MonitorSnapshot> => api.getMonitorSnapshot({ signal }),
    [api],
  );
  const request = useRequest(load);
  const { stale } = useConnection();
  const [pushed, setPushed] = useState<MonitorSnapshot | null>(null);

  useEffect(
    () =>
      socket.subscribeMonitor({
        onEvent: (event) => {
          setPushed(event.data);
        },
      }),
    [socket],
  );

  const { reload } = request;
  const fetched = request.data;
  if (fetched === null && pushed === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading', reload };
  }
  const snapshot =
    fetched !== null && (pushed === null || fetched.sequence > pushed.sequence) ? fetched : pushed;
  if (snapshot === null) {
    return { status: 'loading', reload };
  }
  return {
    status: 'ready',
    snapshot,
    measurement: (name) => snapshot.measurements.find((measurement) => measurement.name === name),
    stale,
    reload,
  };
}
