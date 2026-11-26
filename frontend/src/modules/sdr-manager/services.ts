// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';

/**
 * What the Receivers screen (the SDR Manager) needs from the application: the REST client of the
 * device control, the configuration it edits the receiver settings in (task 327), the test of a
 * remote source, the plugins whose requirements give the recommendations, and the WebSocket client.
 */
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
    | 'getConfig'
    | 'getConfigSchema'
    | 'validateConfigSection'
    | 'saveConfigSection'
    | 'testRemoteSource'
    | 'getPlugins'
    | 'getPlugin'
  >;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}
