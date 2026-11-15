// SPDX-License-Identifier: GPL-3.0-or-later

import { Workflow } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { api, socket } from '../../api';
import { useConnection } from '../../api/connection';
import type { PipelineSummary } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { PipelineDetailCard } from './PipelineDetailCard';
import { PipelineStateBadge } from './PipelineState';
import { lastErrorSummary } from './presentError';
import { type PipelineServices, usePipelines } from './usePipelines';

const APPLICATION_SERVICES: PipelineServices = { api, socket };

function ItemContent({ instance }: { readonly instance: PipelineSummary }) {
  const i18n = useI18n();
  const { t } = i18n;
  return (
    <>
      <span className="pipeline-item-name">{instance.name}</span>
      <span className="pipeline-item-facts">{t('pipelines.chain', { plugin: instance.plugin, pipeline: instance.pipeline })}</span>
      <span className="pipeline-item-facts">
        {t('pipelines.source')}: <code>{instance.source}</code>
      </span>
      <span className="pipeline-item-facts">
        {t('pipelines.satellite')}: {instance.satellite ?? t('pipelines.noSatellite')}
      </span>
      <Badge dot={false}>{instance.autostart ? t('pipelines.autostart') : t('pipelines.manualStart')}</Badge>
      <PipelineStateBadge state={instance.state} />
      {instance.restartNeeded === true && <Badge tone="attention">{t('pipelines.restartNeeded')}</Badge>}
      {instance.lastError !== null && (
        <span className="pipeline-item-error">
          {t('pipelines.lastErrorTitle')}: {lastErrorSummary(instance.lastError, i18n)}
        </span>
      )}
    </>
  );
}

/**
 * The Pipeline Manager: exactly the instances the configuration declares, with their state kept
 * current by the `pipelines.state` channel; the detail of one instance shows its stages, the form
 * of its parameters and its state history, and offers start, stop and restart. With no instance it
 * says where they are declared; nothing is listed for demonstration.
 */
export function PipelineManagerPage({ services = APPLICATION_SERVICES }: { readonly services?: PipelineServices }) {
  const { t } = useI18n();
  const pipelines = usePipelines(services);
  const connection = useConnection();
  const [openName, setOpenName] = useState<string | null>(null);

  const header = (
    <PageHeader
      title={t('modules.pipelineManager')}
      subtitle={t('pipelines.intro')}
      actions={
        <Link className="button button-primary" to="/configuration?section=pipelines&new=reception">
          {t('pipelines.newReception')}
        </Link>
      }
    />
  );
  if (pipelines.status !== 'ready') {
    return (
      <>
        {header}
        {pipelines.status === 'error' ? <ErrorBlock error={pipelines.error} onRetry={pipelines.reload} /> : <LoadingIndicator />}
      </>
    );
  }

  const { instances } = pipelines.list;
  const shown = instances.find((instance) => instance.name === openName) ?? instances[0] ?? null;

  return (
    <>
      {header}
      <div className="pipeline-layout">
        {instances.length === 0 || shown === null ? (
          <Card>
            <CardBody>
              <EmptyState icon={Workflow} title={t('pipelines.emptyTitle')}>
                {t('pipelines.emptyText')}
              </EmptyState>
            </CardBody>
          </Card>
        ) : (
          <>
            <Card>
              <CardHeader title={t('pipelines.listTitle')} />
              <CardBody>
                {connection.status !== 'connected' && <p className="pipeline-muted">{t('pipelines.liveOff')}</p>}
                <ul className="pipeline-list" aria-label={t('pipelines.listLabel')}>
                  {instances.map((instance) => (
                    <li key={instance.name}>
                      <button
                        type="button"
                        className="pipeline-item"
                        aria-pressed={instance.name === shown.name}
                        aria-label={t('pipelines.open', { name: instance.name })}
                        onClick={() => {
                          setOpenName(instance.name);
                        }}
                      >
                        <ItemContent instance={instance} />
                      </button>
                    </li>
                  ))}
                </ul>
              </CardBody>
            </Card>
            <PipelineDetailCard key={shown.name} services={services} summary={shown} onChanged={pipelines.reload} />
          </>
        )}
      </div>
    </>
  );
}
