// SPDX-License-Identifier: GPL-3.0-or-later

import { Satellite } from 'lucide-react';
import { useCallback, useState } from 'react';

import { api as applicationApi } from '../../api';
import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { SatelliteSelected } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { ProfileDetail } from './ProfileDetail';
import { StatusBadge } from './StatusBadge';

export type SatelliteApi = Pick<ApiClient, 'getSatellites' | 'selectSatellite'>;

/** The one pipeline identifier that exists until pipelines do (`DEFAULT_PIPELINE_ID` of `swr-satellite`). */
export const DEFAULT_PIPELINE_ID = 'default';

/**
 * The Satellite Manager: the loaded profiles with their verified data, sources and dates, the
 * active satellite of each pipeline, and the selection. It lists only what the server loaded: with
 * no profile it says so instead of showing examples.
 */
export function SatelliteManagerPage({ api = applicationApi }: { readonly api?: SatelliteApi }) {
  const { t } = useI18n();
  const i18n = useI18n();
  const toasts = useToast();
  const load = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const list = useRequest(load);
  const [openId, setOpenId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [conflict, setConflict] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [silent, setSilent] = useState<SatelliteSelected | null>(null);

  const header = <PageHeader title={t('modules.satelliteManager')} subtitle={t('satellites.intro')} />;
  if (list.data === null) {
    return (
      <>
        {header}
        {list.status === 'error' ? <ErrorBlock error={list.error} onRetry={list.reload} /> : <LoadingIndicator />}
      </>
    );
  }

  const data = list.data;
  const defaultSelection = data.selections.find((selection) => selection.pipelineId === DEFAULT_PIPELINE_ID);
  const shownId = openId ?? defaultSelection?.profileId ?? data.profiles[0]?.profile.id ?? null;
  const shown = data.profiles.find((view) => view.profile.id === shownId) ?? null;
  const nameOf = (id: string | null) => data.profiles.find((view) => view.profile.id === id)?.profile.name ?? id ?? '';

  const select = async (profileId: string) => {
    setBusy(true);
    setFailure(null);
    setConflict(false);
    try {
      const result = await api.selectSatellite(DEFAULT_PIPELINE_ID, profileId, data.revision);
      toasts.notify({ role: 'success', message: t('satellites.selectedToast') });
      setSilent(result.notTransmitting ? result : null);
      list.reload();
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
      } else {
        setFailure(presentApiError(error, i18n).message);
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {header}
      {conflict && (
        <Alert tone="error" title={t('satellites.conflictTitle')}>
          <p>{t('satellites.conflictText')}</p>
          <Button
            variant="secondary"
            onClick={() => {
              setConflict(false);
              list.reload();
            }}
          >
            {t('satellites.reload')}
          </Button>
        </Alert>
      )}
      {failure !== null && (
        <Alert tone="error" title={t('satellites.selectFailed')}>
          {failure}
        </Alert>
      )}
      {silent !== null && (
        <Alert tone="attention" title={t('satellites.notTransmittingTitle')}>
          {t('satellites.notTransmittingText', {
            status: t(`satellites.status.${silent.status}` as TranslationKey),
          })}
        </Alert>
      )}
      {data.skipped.length > 0 && (
        <Alert tone="attention" title={t('satellites.skippedTitle')}>
          <p>{t('satellites.skippedText')}</p>
          <ul>
            {data.skipped.map((skipped) => (
              <li key={skipped.origin}>
                <code>{skipped.origin}</code>: {skipped.reasons.join('; ')}
              </li>
            ))}
          </ul>
        </Alert>
      )}
      {data.ignoredOverrides.length > 0 && (
        <Alert tone="attention" title={t('satellites.ignoredTitle')}>
          <p>{t('satellites.ignoredText')}</p>
          <ul>
            {data.ignoredOverrides.map((ignored) => (
              <li key={ignored.key}>
                <code>{ignored.key}</code>:{' '}
                {t(`satellites.ignoredReason.${ignored.reason}` as TranslationKey)}
              </li>
            ))}
          </ul>
        </Alert>
      )}
      <div className="satellite-layout">
        <Card>
          <CardHeader title={t('satellites.selectionTitle')} />
          <CardBody>
            <ul className="satellite-selections">
              {data.selections.map((selection) => (
                <li key={selection.pipelineId}>
                  <strong>{t('satellites.pipeline', { id: selection.pipelineId })}</strong>
                  {selection.profileId === null ? (
                    <p>{t('satellites.noSelection')}</p>
                  ) : (
                    <p>
                      {nameOf(selection.profileId)}{' '}
                      {selection.status !== null && <StatusBadge status={selection.status} />}
                      <span className="satellite-provenance">
                        {selection.source === 'configured'
                          ? t('satellites.sourceConfigured')
                          : t('satellites.sourceSuggested')}
                      </span>
                    </p>
                  )}
                  {selection.staleProfileId !== null && (
                    <p>{t('satellites.stale', { id: selection.staleProfileId })}</p>
                  )}
                </li>
              ))}
            </ul>
          </CardBody>
        </Card>
        {data.profiles.length === 0 ? (
          <Card>
            <CardBody>
              <EmptyState icon={Satellite} title={t('satellites.emptyTitle')}>
                {t('satellites.emptyText')}
              </EmptyState>
            </CardBody>
          </Card>
        ) : (
          <>
            <Card>
              <CardHeader title={t('satellites.listTitle')} />
              <CardBody>
                <ul className="satellite-list" aria-label={t('satellites.listLabel')}>
                  {data.profiles.map((view) => (
                    <li key={view.profile.id}>
                      <button
                        type="button"
                        className="satellite-item"
                        aria-pressed={view.profile.id === shownId}
                        aria-label={t('satellites.open', { name: view.profile.name })}
                        onClick={() => {
                          setOpenId(view.profile.id);
                        }}
                      >
                        <span className="satellite-item-name">{view.profile.name}</span>
                        <span className="satellite-item-operator">{view.profile.operator}</span>
                        <span className="satellite-item-badges">
                          <StatusBadge status={view.profile.status.value} />
                          {view.suggested && <Badge tone="info">{t('satellites.suggested')}</Badge>}
                          {view.profile.synthetic && <Badge tone="attention">{t('satellites.synthetic')}</Badge>}
                        </span>
                        {view.selectedBy.length > 0 && (
                          <span className="satellite-provenance">
                            {t('satellites.inUse', { pipelines: view.selectedBy.join(', ') })}
                          </span>
                        )}
                      </button>
                    </li>
                  ))}
                </ul>
              </CardBody>
            </Card>
            {shown === null ? (
              <p>{t('satellites.noDetail')}</p>
            ) : (
              <ProfileDetail
                view={shown}
                pipelineId={DEFAULT_PIPELINE_ID}
                busy={busy}
                onSelect={() => void select(shown.profile.id)}
              />
            )}
          </>
        )}
      </div>
    </>
  );
}
