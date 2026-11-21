// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';

/** What the Spectrum Analyzer needs from the application: the REST client and the WebSocket client. */
export interface SpectrumServices {
  readonly api: Pick<
    ApiClient,
    | 'getSdrDevices'
    | 'getSatellites'
    | 'rescanSdrDevices'
    | 'getSdrCapabilities'
    | 'probeSdrDevice'
    | 'getSdrDeviceStatus'
    | 'connectSdrDevice'
    | 'changeSdrSettings'
    | 'getSpectrum'
    | 'changeSpectrum'
    | 'getSignalQuality'
    | 'setQualityBand'
    | 'clearQualityBand'
    | 'getPipelines'
  >;
  readonly socket: Pick<SocketClient, 'subscribe' | 'subscribeSpectrum'>;
}
