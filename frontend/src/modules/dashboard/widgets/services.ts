// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { ApiClient } from '../../../api/client';
import type { SocketClient } from '../../../api/socket';

import type { ProcessingServices } from '../ProcessingBlock';
import type { SdrBlockServices } from '../SdrBlock';
import type { MonitorServices } from '../useMonitor';
import type { DashboardServices } from '../useSystemOverview';

/** What the image strip, the event log and the spectrum read: the indexed products, the alerts, the receptions, the receivers and the product notices. */
export interface ContentServices {
  readonly api: Pick<ApiClient, 'getProducts' | 'getAlerts' | 'acknowledgeAlert' | 'getReceptions' | 'getSdrDevices' | 'rescanSdrDevices' | 'getSdrCapabilities' | 'probeSdrDevice'> & Partial<Pick<ApiClient, 'getProductFacets' | 'getCatalog'>>;
  readonly socket: Pick<SocketClient, 'subscribe' | 'subscribeSpectrum'>;
}

/** The services the widgets read from (REST and WebSocket), given once by the dashboard page. */
export interface WidgetServices {
  readonly overview: DashboardServices;
  readonly monitor: MonitorServices;
  readonly sdr: SdrBlockServices;
  readonly processing: ProcessingServices;
  readonly content: ContentServices;
}

export const WidgetServicesContext = createContext<WidgetServices | null>(null);

export function useWidgetServices(): WidgetServices {
  const services = useContext(WidgetServicesContext);
  if (services === null) throw new Error('A dashboard widget needs the WidgetServicesContext');
  return services;
}
