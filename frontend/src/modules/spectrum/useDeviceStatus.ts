// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isSdrStatusChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import { SDR_STATUS_CHANNEL, type SdrDeviceStatus } from '../../api/types';
import { useRequest } from '../../api/useRequest';

export interface DeviceStatusServices {
  readonly api: Pick<ApiClient, 'getSdrDeviceStatus'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

export type DeviceStatusState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly value: SdrDeviceStatus;
      /** Takes the status a command answered with, before the channel repeats it. */
      readonly accept: (status: SdrDeviceStatus) => void;
    };

/**
 * The status of one device: read when the device changes and kept current by the `sdr.status`
 * channel, which carries the status of every device the station owns. A device the station does
 * not own is read once; the list of devices says when that changes.
 */
export function useDeviceStatus(
  { api, socket }: DeviceStatusServices,
  device: string,
  lifecycle: string | null,
): DeviceStatusState {
  // The life cycle comes from the device list; a change of it (connected, disconnected) reads the status again.
  const load = useCallback(
    (signal: AbortSignal) => api.getSdrDeviceStatus(device, { signal }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, device, lifecycle],
  );
  const request = useRequest(load);
  const [pushed, setPushed] = useState<{ readonly device: string; readonly lifecycle: string | null; readonly value: SdrDeviceStatus } | null>(null);

  useEffect(
    () =>
      socket.subscribe(SDR_STATUS_CHANNEL, isSdrStatusChanged, {
        onEvent: (event) => {
          const mine = event.data.devices.find((entry) => entry.device === device);
          if (mine !== undefined) setPushed({ device, lifecycle, value: mine });
        },
      }),
    [socket, device, lifecycle],
  );

  const accept = useCallback(
    (status: SdrDeviceStatus) => {
      setPushed({ device, lifecycle, value: status });
    },
    [device, lifecycle],
  );

  const current = pushed?.device === device && pushed.lifecycle === lifecycle ? pushed.value : null;
  // While it is read again the previous status stays on screen, so the plot does not blink.
  const value = current ?? request.data;
  if (value !== null && value.device === device) return { status: 'ready', value, accept };
  if (request.status === 'error') return { status: 'error', error: request.error, reload: request.reload };
  return { status: 'loading' };
}
