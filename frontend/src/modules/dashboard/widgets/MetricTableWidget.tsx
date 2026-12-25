// SPDX-License-Identifier: GPL-3.0-or-later

import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import type { WidgetProps } from '../../../shared/widgets/types';
import { isSnapshotGroup, SnapshotGroupTable } from './SnapshotGroupTable';
import { StandardState } from '../../../shared/widgets/WidgetBody';
import { GeneralInformation } from '../GeneralInformation';
import { ProcessingBlock } from '../ProcessingBlock';
import { SdrBlock } from '../SdrBlock';
import { useSystemOverview } from '../useSystemOverview';
import { useDashboardLook } from '../../../shared/widgets/look';
import { FACT_GROUPS, FactsTable, ReceptionPath } from './FactsTable';
import { useWidgetServices } from './services';

function General() {
  const { overview: services } = useWidgetServices();
  const overview = useSystemOverview(services);
  if (overview.status === 'loading') return <LoadingIndicator />;
  if (overview.status === 'error') return <ErrorBlock error={overview.error} onRetry={overview.reload} />;
  return <GeneralInformation info={overview.info} state={overview.state} uptimeSeconds={overview.uptimeSeconds} stale={overview.stale} />;
}

/**
 * One group of values. The groups `general`, `receiver` and `processing` are the blocks of the dashboard of
 * before ADR-044; `resources`, `losses` and `disk` are read from the live snapshot of the monitor (task 409).
 */
export default function MetricTableWidget({ options }: WidgetProps) {
  const services = useWidgetServices();
  const analytics = useDashboardLook() === 'analytics';
  const group = options['group'];
  if (group === 'path') return <ReceptionPath />;
  if (analytics) {
    const facts = FACT_GROUPS.find((entry) => entry === group);
    if (facts !== undefined) return <FactsTable group={facts} />;
  }
  switch (group) {
    case 'general':
      return <General />;
    case 'receiver':
      return <SdrBlock services={services.sdr} />;
    case 'processing':
      return <ProcessingBlock services={services.processing} />;
    default:
      return isSnapshotGroup(group) ? <SnapshotGroupTable group={group} /> : <StandardState state="notImplemented" />;
  }
}
