// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { ProcessingServices } from '../ProcessingBlock';
import type { SdrBlockServices } from '../SdrBlock';
import type { MonitorServices } from '../useMonitor';
import type { DashboardServices } from '../useSystemOverview';

/** The services the widgets read from (REST and WebSocket), given once by the dashboard page. */
export interface WidgetServices {
  readonly overview: DashboardServices;
  readonly monitor: MonitorServices;
  readonly sdr: SdrBlockServices;
  readonly processing: ProcessingServices;
}

export const WidgetServicesContext = createContext<WidgetServices | null>(null);

export function useWidgetServices(): WidgetServices {
  const services = useContext(WidgetServicesContext);
  if (services === null) throw new Error('A dashboard widget needs the WidgetServicesContext');
  return services;
}
