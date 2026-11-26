// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { api as applicationApi } from '../../api';
import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { SatelliteSelected } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { CollectionScreen, type ScreenDescription } from '../../shared/collection';
import { satelliteItem } from './satelliteDescription';
import { StatusBadge } from './StatusBadge';

export type SatelliteApi = Pick<ApiClient, 'getSatellites' | 'selectSatellite'>;

/** The one pipeline identifier that exists until pipelines do (`DEFAULT_PIPELINE_ID` of `swr-satellite`). */
export const DEFAULT_PIPELINE_ID = 'default';

/**
 * The Satellite Manager as a collection screen (task 329, ADR-038): the loaded profiles with their
 * status, the chosen one (`/satellite-manager/<profile>/<section>`) in the sections Overview,
 * Transmissions and Receptions, every verified value with its source and date. The active satellite
 * of each pipeline and the notices of the list are above the list. It lists only what the server
 * loaded: with no profile it says so instead of showing examples.
 */
export function SatelliteManagerPage({ api = applicationApi }: { readonly api?: SatelliteApi }) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const toasts = useToast();
  const canSelect = useCan('satellites.manage');
  const load = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const list = useRequest(load);
  const [busy, setBusy] = useState(false);
  const [conflict, setConflict] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [silent, setSilent] = useState<SatelliteSelected | null>(null);

  if (list.data === null) {
    return (
      <>
        <PageHeader title={t('modules.satelliteManager')} subtitle={t('satellites.intro')} />
        {list.status === 'error' ? <ErrorBlock error={list.error} onRetry={list.reload} /> : <LoadingIndicator />}
      </>
    );
  }

  const data = list.data;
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

  const toolbar = (
    <div className="satellite-notices">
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
          {t('satellites.notTransmittingText', { status: t(`satellites.status.${silent.status}` as TranslationKey) })}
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
                <code>{ignored.key}</code>: {t(`satellites.ignoredReason.${ignored.reason}` as TranslationKey)}
              </li>
            ))}
          </ul>
        </Alert>
      )}
      <section aria-label={t('satellites.selectionTitle')}>
        <h2 className="satellite-subtitle">{t('satellites.selectionTitle')}</h2>
        <ul className="satellite-selections">
          {data.selections.map((selection) => (
            <li key={selection.pipelineId}>
              <strong>{t('satellites.pipeline', { id: selection.pipelineId })}</strong>
              {selection.profileId === null ? (
                <p>{t('satellites.noSelection')}</p>
              ) : (
                <p>
                  {nameOf(selection.profileId)} {selection.status !== null && <StatusBadge status={selection.status} />}
                  <span className="satellite-provenance">
                    {selection.source === 'configured' ? t('satellites.sourceConfigured') : t('satellites.sourceSuggested')}
                  </span>
                </p>
              )}
              {selection.staleProfileId !== null && <p>{t('satellites.stale', { id: selection.staleProfileId })}</p>}
            </li>
          ))}
        </ul>
      </section>
    </div>
  );

  const texts = { t, formatNumber };
  const description: ScreenDescription = {
    module: 'satellite-manager',
    title: t('modules.satelliteManager'),
    purpose: t('satellites.intro'),
    noun: { one: t('satellites.noun.one'), many: t('satellites.noun.many') },
    summaryColumns: [
      { id: 'orbit', label: t('satellites.summary.orbit') },
      { id: 'frequency', label: t('satellites.summary.frequency') },
      { id: 'plugin', label: t('satellites.plugin') },
    ],
    items: data.profiles.map((view) =>
      satelliteItem(
        {
          view,
          pipelineId: DEFAULT_PIPELINE_ID,
          busy,
          canSelect,
          onSelect: () => {
            void select(view.profile.id);
          },
        },
        texts,
      ),
    ),
    empty: { title: t('satellites.emptyTitle'), text: t('satellites.emptyText') },
    toolbar,
  };
  return <CollectionScreen description={description} />;
}
