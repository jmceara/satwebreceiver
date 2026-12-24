// SPDX-License-Identifier: GPL-3.0-or-later

import { lazy, Suspense, useMemo } from 'react';

import { api, socket } from '../../api';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useEffectiveDashboardStyle } from '../../shared/widgets/useDashboardStore';
import type { ProcessingServices } from './ProcessingBlock';
import { APPLICATION_RECOVERY, RecoveryNotice } from './RecoveryNotice';
import type { SdrBlockServices } from './SdrBlock';
import type { RecoveryApi } from '../../api/recovery';
import type { MonitorServices } from './useMonitor';
import type { DashboardServices } from './useSystemOverview';
import { WIDGET_REGISTRY } from './catalogue';
import { DASHBOARD_STYLES_DATA } from './styles';
import { WidgetServicesContext, type WidgetServices } from './widgets/services';

/** The engine, with the edit mode and the picker, is a chunk of its own (ADR-044, budgets). */
const DashboardEngine = lazy(() => import('../../shared/widgets/DashboardEngine').then((module) => ({ default: module.DashboardEngine })));

const APPLICATION_SERVICES: DashboardServices = { api, socket };
const APPLICATION_MONITOR: MonitorServices = { api, socket };
const APPLICATION_SDR: SdrBlockServices = { api, socket };

/**
 * The Dashboard: the recovery notice of the station (while one is open) above the widget engine, which draws the
 * layout of the person for the chosen style (ADR-044). Every widget shows real data or a standard state;
 * nothing is simulated.
 */
export function DashboardPage({
  services = APPLICATION_SERVICES,
  monitorServices = APPLICATION_MONITOR,
  sdrServices = APPLICATION_SDR,
  processingServices = { pipelines: { api, socket }, monitor: monitorServices },
  recoveryServices = APPLICATION_RECOVERY,
}: {
  readonly services?: DashboardServices;
  readonly monitorServices?: MonitorServices;
  readonly sdrServices?: SdrBlockServices;
  readonly processingServices?: ProcessingServices;
  /** The recovery reports (task 158); the application's by default. */
  readonly recoveryServices?: RecoveryApi | undefined;
}) {
  const { t } = useI18n();
  const styleId = useEffectiveDashboardStyle();
  const style = DASHBOARD_STYLES_DATA[styleId] ?? DASHBOARD_STYLES_DATA['widgets-story'];
  const widgetServices = useMemo<WidgetServices>(
    () => ({ overview: services, monitor: monitorServices, sdr: sdrServices, processing: processingServices }),
    [services, monitorServices, sdrServices, processingServices],
  );

  return (
    <>
      <PageHeader title={t('modules.dashboard')} />
      <div className="dashboard">
        <RecoveryNotice services={recoveryServices} />
        {style !== undefined && (
          <WidgetServicesContext.Provider value={widgetServices}>
            <Suspense fallback={<LoadingIndicator />}>
              <DashboardEngine key={style.id} style={style} registry={WIDGET_REGISTRY} />
            </Suspense>
          </WidgetServicesContext.Provider>
        )}
      </div>
    </>
  );
}
