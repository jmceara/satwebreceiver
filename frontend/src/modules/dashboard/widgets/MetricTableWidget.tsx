// SPDX-License-Identifier: GPL-3.0-or-later

import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import type { WidgetProps } from '../../../shared/widgets/types';
import { StandardState } from '../../../shared/widgets/WidgetBody';
import { GeneralInformation } from '../GeneralInformation';
import { ProcessingBlock } from '../ProcessingBlock';
import { SdrBlock } from '../SdrBlock';
import { useSystemOverview } from '../useSystemOverview';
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
 * before ADR-044; the others have no data source drawn yet (task 409) and say so.
 */
export default function MetricTableWidget({ options }: WidgetProps) {
  const services = useWidgetServices();
  switch (options['group']) {
    case 'general':
      return <General />;
    case 'receiver':
      return <SdrBlock services={services.sdr} />;
    case 'processing':
      return <ProcessingBlock services={services.processing} />;
    default:
      return <StandardState state="notImplemented" />;
  }
}
