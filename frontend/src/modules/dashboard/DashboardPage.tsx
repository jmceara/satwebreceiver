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
import { NotImplementedBlock } from './NotImplementedBlock';
import { ProcessingBlock, type ProcessingServices } from './ProcessingBlock';
import { ResourcesBlock } from './ResourcesBlock';
import type { MonitorServices } from './useMonitor';
import { useSystemOverview, type DashboardServices } from './useSystemOverview';

const APPLICATION_SERVICES: DashboardServices = { api, socket };
const APPLICATION_MONITOR: MonitorServices = { api, socket };

/**
 * The Dashboard: the general information block and the resources block (CPU, memory, temperature)
 * with the real data of the backend, the processing block, and a block in the `Not Implemented` state for each kind of
 * information that does not exist yet. Nothing is simulated.
 */
export function DashboardPage({
  services = APPLICATION_SERVICES,
  monitorServices = APPLICATION_MONITOR,
  processingServices = { pipelines: { api, socket }, monitor: monitorServices },
}: {
  readonly services?: DashboardServices;
  readonly monitorServices?: MonitorServices;
  readonly processingServices?: ProcessingServices;
}) {
  const { t } = useI18n();
  const overview = useSystemOverview(services);

  return (
    <>
      <PageHeader title={t('modules.dashboard')} />
      <div className="dashboard">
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
        <div className="dashboard-blocks">
          <NotImplementedBlock title={t('dashboard.sdrTitle')} text={t('dashboard.sdrText')} />
        </div>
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
