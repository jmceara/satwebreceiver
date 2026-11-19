// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';

/** What the SDR Manager needs from the application: the REST client of the device control and the WebSocket client. */
export interface SdrManagerServices {
  readonly api: Pick<
    ApiClient,
    | 'getSdrDevices'
    | 'rescanSdrDevices'
    | 'getSdrCapabilities'
    | 'probeSdrDevice'
    | 'getSdrDeviceStatus'
    | 'connectSdrDevice'
    | 'disconnectSdrDevice'
    | 'changeSdrSettings'
  >;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}
