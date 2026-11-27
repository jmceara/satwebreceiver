// SPDX-License-Identifier: GPL-3.0-or-later

import { api, socket } from '../../api';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { GeneralInformation } from './GeneralInformation';
import { ProcessingBlock, type ProcessingServices } from './ProcessingBlock';
import { APPLICATION_RECOVERY, RecoveryNotice } from './RecoveryNotice';
import { ResourcesBlock } from './ResourcesBlock';
import { SdrBlock, type SdrBlockServices } from './SdrBlock';
import type { RecoveryApi } from '../../api/recovery';
import type { MonitorServices } from './useMonitor';
import { useSystemOverview, type DashboardServices } from './useSystemOverview';

const APPLICATION_SERVICES: DashboardServices = { api, socket };
const APPLICATION_MONITOR: MonitorServices = { api, socket };
const APPLICATION_SDR: SdrBlockServices = { api, socket };

/**
 * The Dashboard: the general information block and the resources block (CPU, memory, temperature)
 * with the real data of the backend, the SDR block and the processing block, preceded by the report
 * of a recovery after an unexpected shutdown while one is open. Nothing is simulated.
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
  const overview = useSystemOverview(services);

  return (
    <>
      <PageHeader title={t('modules.dashboard')} />
      <div className="dashboard">
        <RecoveryNotice services={recoveryServices} />
        <Card>
          <CardHeader title={t('dashboard.generalTitle')} />
          <CardBody>
            {overview.status === 'loading' && <LoadingIndicator />}
            {overview.status === 'error' && <ErrorBlock error={overview.error} onRetry={overview.reload} />}
            {overview.status === 'ready' && (
              <GeneralInformation
                info={overview.info}
                state={overview.state}
                uptimeSeconds={overview.uptimeSeconds}
                stale={overview.stale}
              />
            )}
          </CardBody>
        </Card>
        <Card>
          <CardHeader title={t('dashboard.resourcesTitle')} />
          <CardBody>
            <ResourcesBlock services={monitorServices} />
          </CardBody>
        </Card>
        <Card>
          <CardHeader title={t('dashboard.sdrTitle')} />
          <CardBody>
            <SdrBlock services={sdrServices} />
          </CardBody>
        </Card>
        <Card>
          <CardHeader title={t('dashboard.processingTitle')} />
          <CardBody>
            <ProcessingBlock services={processingServices} />
          </CardBody>
        </Card>
      </div>
    </>
  );
}
