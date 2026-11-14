// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { isSdrDevicesChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import { SDR_DEVICES_CHANNEL, type SdrDeviceList } from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the SDR device list needs from the application. */
export interface SdrDeviceServices {
  readonly api: Pick<ApiClient, 'getSdrDevices' | 'rescanSdrDevices' | 'getSdrCapabilities' | 'probeSdrDevice'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/** What the last press of Refresh came to. */
export type RescanOutcome =
  | {
      readonly kind: 'done';
      readonly added: number;
      readonly removed: number;
      readonly changed: number;
      /** Drivers whose scan was postponed because one of their units is receiving. */
      readonly postponed: readonly string[];
    }
  | { readonly kind: 'refused'; readonly reason: 'inProgress' | 'tooSoon' }
  | { readonly kind: 'failed'; readonly error: unknown };

export type SdrDevicesState =
  | { readonly status: 'loading'; readonly reload: () => void }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly list: SdrDeviceList;
      readonly reload: () => void;
      /** Whether a rescan is running (Refresh is disabled meanwhile). */
      readonly refreshing: boolean;
      readonly refresh: () => void;
      readonly outcome: RescanOutcome | null;
    };

/**
 * The SDR devices: `GET /api/v1/sdr/devices` when the screen opens, the `sdr.devices` channel while
 * it is connected, and the rescan of the Refresh button. A pushed list or the answer of a rescan
 * is shown until a newer request answers; the channel is optional.
 */
export function useSdrDevices({ api, socket }: SdrDeviceServices): SdrDevicesState {
  const load = useCallback((signal: AbortSignal) => api.getSdrDevices({ signal }), [api]);
  const request = useRequest(load);
  const [pushed, setPushed] = useState<SdrDeviceList | null>(null);
  const [seen, setSeen] = useState(request.data);
  if (seen !== request.data) {
    setSeen(request.data);
    setPushed(null);
  }
  const [refreshing, setRefreshing] = useState(false);
  const [outcome, setOutcome] = useState<RescanOutcome | null>(null);
  const running = useRef(false);

  useEffect(
    () =>
      socket.subscribe(SDR_DEVICES_CHANNEL, isSdrDevicesChanged, {
        onEvent: (event) => {
          setPushed(event.data);
        },
      }),
    [socket],
  );

  const refresh = useCallback(() => {
    if (running.current) return;
    running.current = true;
    setRefreshing(true);
    setOutcome(null);
    api.rescanSdrDevices().then(
      (result) => {
        running.current = false;
        setRefreshing(false);
        setPushed(result);
        setOutcome({
          kind: 'done',
          added: result.scan.added,
          removed: result.scan.removed,
          changed: result.scan.changed,
          postponed: result.scan.postponedDrivers,
        });
      },
      (error: unknown) => {
        running.current = false;
        setRefreshing(false);
        if (isApiClientError(error) && error.code === 'api.rescan_in_progress') {
          setOutcome({ kind: 'refused', reason: 'inProgress' });
        } else if (isApiClientError(error) && error.code === 'api.rescan_rate_limited') {
          setOutcome({ kind: 'refused', reason: 'tooSoon' });
        } else {
          setOutcome({ kind: 'failed', error });
        }
      },
    );
  }, [api]);

  const { reload } = request;
  const list = pushed ?? request.data;
  if (list === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading', reload };
  }
  return { status: 'ready', list, reload, refreshing, refresh, outcome };
}
