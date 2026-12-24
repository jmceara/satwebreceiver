// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { useI18n } from '../../i18n/useI18n';
import { PipelineStateBadge } from '../pipeline-manager/PipelineState';
import { usePipelines, type PipelineListServices } from '../pipeline-manager/usePipelines';

/**
 * What the station is doing now, from the state of its pipelines (the `pipelines.state` channel): each running pipeline with its
 * satellite, a warning or an error in words, or that none is running. It states the state of the pipelines, not that a signal is
 * being received. Nothing is drawn until the first answer, and a failed answer draws nothing (the widgets say why).
 */
export function ReceptionBanner({ services }: { readonly services: PipelineListServices }) {
  const { t } = useI18n();
  const pipelines = usePipelines(services);
  if (pipelines.status !== 'ready') return null;
  const { instances } = pipelines.list;
  const active = instances.filter((instance) => instance.state.name !== 'Stopped' && instance.state.name !== 'Available');
  return (
    <div className="reception-banner" role="status" data-active={active.length > 0}>
      {instances.length === 0 ? (
        <p>
          {t('receptionBanner.none')} <Link to="/pipeline-manager">{t('dashboard.processingManager')}</Link>
        </p>
      ) : active.length === 0 ? (
        <p>
          {t('receptionBanner.idle')} <Link to="/pipeline-manager">{t('dashboard.processingManager')}</Link>
        </p>
      ) : (
        <ul>
          {active.map((instance) => (
            <li key={instance.name}>
              <PipelineStateBadge state={instance.state} />
              <span>{instance.satellite ?? instance.name}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
