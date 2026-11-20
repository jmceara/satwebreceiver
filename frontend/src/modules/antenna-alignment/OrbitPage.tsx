// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { OrbitalOverview, OrbitalRefreshReport } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { StateBadge } from '../../components/StateBadge';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { useCommand } from '../spectrum/useCommand';
import { OrbitSatellites } from './OrbitSatellites';
import { RefreshReportView } from './OrbitReports';
import { OrbitUpload } from './OrbitUpload';
import { newerReport, orbitalDataWithEnabled } from './orbitModel';

export type OrbitApi = Pick<
  ApiClient,
  | 'getConfig'
  | 'saveConfigSection'
  | 'getOrbital'
  | 'refreshOrbital'
  | 'uploadOrbital'
  | 'deleteOrbital'
  | 'getOrbitalPosition'
>;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

type Notice = { readonly tone: 'success' | 'error'; readonly text: string };

/** How often the list is read again while a refresh runs, in milliseconds. */
const RUNNING_POLL_MS = 3000;

/** The Orbit page: the network policy, the refresh, the upload of a file and the stored orbital elements (task 110). */
export function OrbitPage({ api }: { readonly api: OrbitApi }) {
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadOverview = useCallback((signal: AbortSignal) => api.getOrbital({ signal }), [api]);
  const config = useRequest(loadConfig);
  const overview = useRequest(loadOverview);
  if (config.data === null) {
    return config.status === 'error' ? <ErrorBlock error={config.error} onRetry={config.reload} /> : <LoadingIndicator />;
  }
  if (overview.data === null) {
    return overview.status === 'error' ? (
      <ErrorBlock error={overview.error} onRetry={overview.reload} />
    ) : (
      <LoadingIndicator />
    );
  }
  const antenna = isRecord(config.data.settings.antenna) ? config.data.settings.antenna : {};
  return (
    <>
      {overview.status === 'error' && <ErrorBlock error={overview.error} onRetry={overview.reload} />}
      <OrbitView
        key={config.data.revision}
        api={api}
        revision={config.data.revision}
        section={antenna}
        overview={overview.data}
        onReloadOverview={overview.reload}
        onReloadConfig={() => {
          config.reload();
          overview.reload();
        }}
      />
    </>
  );
}

interface OrbitViewProps {
  readonly api: OrbitApi;
  readonly revision: string;
  /** The `antenna` section as stored. */
  readonly section: Record<string, unknown>;
  readonly overview: OrbitalOverview;
  readonly onReloadOverview: () => void;
  readonly onReloadConfig: () => void;
}

function OrbitView({ api, revision: initialRevision, section: initialSection, overview, onReloadOverview, onReloadConfig }: OrbitViewProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const { fetch: fetchState } = overview;
  const [revision, setRevision] = useState(initialRevision);
  const [section, setSection] = useState(initialSection);
  const [enabled, setEnabled] = useState(fetchState.enabled);
  const [message, setMessage] = useState<Notice | null>(null);
  const [conflict, setConflict] = useState(false);
  const [saving, setSaving] = useState(false);
  const [report, setReport] = useState<OrbitalRefreshReport | null>(null);
  const refresh = useCommand(() => api.refreshOrbital());

  // While a refresh runs (started here or by the schedule) the list is read again until it ends.
  const running = fetchState.running || refresh.pending;
  useEffect(() => {
    if (!fetchState.running) return undefined;
    const timer = setInterval(onReloadOverview, RUNNING_POLL_MS);
    return () => {
      clearInterval(timer);
    };
  }, [fetchState.running, onReloadOverview]);

  /** Saves the whole `antenna` section with the switch set, keeping everything else as stored. */
  const persist = async (next: boolean) => {
    setSaving(true);
    setMessage(null);
    try {
      const values = { ...section, orbitalData: orbitalDataWithEnabled(section.orbitalData, next) };
      const saved = await api.saveConfigSection('antenna', values, revision);
      setRevision(saved.revision);
      setSection(values);
      setEnabled(next);
      setMessage({ tone: 'success', text: t('antennaAlignment.orbit.source.saved') });
      onReloadOverview();
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
      } else {
        setMessage({ tone: 'error', text: `${t('antennaAlignment.orbit.source.saveFailed')} ${presentApiError(error, i18n).message}` });
      }
    } finally {
      setSaving(false);
    }
  };

  const blocked: 'unavailable' | 'off' | 'running' | null = !fetchState.available
    ? 'unavailable'
    : !enabled
      ? 'off'
      : running
        ? 'running'
        : null;
  const blockedKey: Record<'unavailable' | 'off' | 'running', TranslationKey> = {
    unavailable: 'antennaAlignment.orbit.refresh.reasonUnavailable',
    off: 'antennaAlignment.orbit.refresh.reasonOff',
    running: 'antennaAlignment.orbit.refresh.reasonRunning',
  };
  const refreshFailure = refresh.error === null ? null : presentApiError(refresh.error, i18n);
  const shownReport = newerReport(fetchState.lastRefresh, report);

  const startRefresh = () => {
    void refresh.run().then((answer) => {
      if (answer !== null) setReport(answer);
      // Also after a refusal: a refresh may be running, or the option may have changed elsewhere.
      onReloadOverview();
    });
  };

  return (
    <div className="orbit-page">
      <Card>
        <CardHeader title={t('antennaAlignment.orbit.source.title')} />
        <CardBody>
          <p>{t('antennaAlignment.orbit.intro')}</p>
          <p>
            <strong>{t('antennaAlignment.orbit.source.policy')}</strong>
          </p>
          {!fetchState.available && (
            <p>
              <StateBadge state="Unsupported" /> <span>{t('antennaAlignment.orbit.source.unsupportedReason')}</span>
            </p>
          )}
          {conflict && (
            <Alert tone="attention" title={t('antennaAlignment.orbit.source.conflictTitle')}>
              {t('antennaAlignment.orbit.source.conflictText')}{' '}
              <Button variant="secondary" onClick={onReloadConfig}>
                {t('antennaAlignment.orbit.source.reload')}
              </Button>
            </Alert>
          )}
          <Can permission="config.change">
          <Switch
            label={t('antennaAlignment.orbit.source.switch')}
            help={t(enabled ? 'antennaAlignment.orbit.source.switchHelpOn' : 'antennaAlignment.orbit.source.switchHelpOff')}
            checked={enabled}
            disabled={saving || !fetchState.available}
            onChange={(event) => {
              void persist(event.target.checked);
            }}
          />
          </Can>
          {saving && <p className="field-note">{t('antennaAlignment.orbit.source.saving')}</p>}
          {message !== null && <Alert tone={message.tone}>{message.text}</Alert>}

          <h3 className="orbit-subheading">{t('antennaAlignment.orbit.source.sourcesTitle')}</h3>
          {fetchState.sources.length === 0 ? (
            <p className="field-note">{t('antennaAlignment.orbit.source.sourcesNone')}</p>
          ) : (
            <ul aria-label={t('antennaAlignment.orbit.source.sourcesTitle')} className="satellite-list" data-testid="orbit-sources">
              {fetchState.sources.map((source) => (
                <li key={source.id} data-testid={`orbit-source-${source.id}`}>
                  <h4>{source.name}</h4>
                  <dl>
                    <dt>{t('antennaAlignment.orbit.source.url')}</dt>
                    <dd>
                      <code className="orbit-url">{source.url}</code>
                    </dd>
                    <dt>{t('antennaAlignment.orbit.source.format')}</dt>
                    <dd>{t(`antennaAlignment.orbit.source.formats.${source.format}` as TranslationKey)}</dd>
                  </dl>
                </li>
              ))}
            </ul>
          )}
          <p className="field-note">{t('antennaAlignment.orbit.source.placeholderNote', { placeholder: '{noradId}' })}</p>
          <dl className="orbit-facts">
            <dt>{t('antennaAlignment.orbit.source.refreshEvery')}</dt>
            <dd>{t('antennaAlignment.orbit.source.refreshHours', { count: fetchState.refreshHours })}</dd>
            <dt>{t('antennaAlignment.orbit.source.warnAfter')}</dt>
            <dd>{t('antennaAlignment.orbit.source.warnDays', { count: fetchState.warnAfterDays })}</dd>
          </dl>
          <p className="field-note">{t('antennaAlignment.orbit.source.editNote')}</p>
        </CardBody>
      </Card>

      <Card>
        <CardHeader title={t('antennaAlignment.orbit.refresh.title')} />
        <CardBody>
          <p>{t('antennaAlignment.orbit.refresh.intro')}</p>
          {running && (
            <p role="status">
              <StateBadge state="Running" /> <span>{t('antennaAlignment.orbit.refresh.running')}</span>
            </p>
          )}
          <Can permission="satellites.manage">
          <div className="form-actions orbit-actions">
            <Button
              variant="primary"
              disabled={blocked !== null || refresh.pending}
              aria-describedby={blocked === null ? undefined : 'orbit-refresh-reason'}
              onClick={startRefresh}
            >
              {refresh.pending ? t('antennaAlignment.orbit.refresh.refreshing') : t('antennaAlignment.orbit.refresh.button')}
            </Button>
          </div>
          </Can>
          {blocked !== null && (
            <p id="orbit-refresh-reason" className="field-note" data-testid="orbit-refresh-reason">
              {t(blockedKey[blocked])}
            </p>
          )}
          {refreshFailure !== null && (
            <Alert tone="error" title={t('antennaAlignment.orbit.refresh.failedTitle')}>
              {refreshFailure.message}
            </Alert>
          )}
          <h3 className="orbit-subheading">{t('antennaAlignment.orbit.refresh.lastTitle')}</h3>
          {shownReport === null ? (
            <p className="field-note">{t('antennaAlignment.orbit.refresh.none')}</p>
          ) : (
            <RefreshReportView report={shownReport} />
          )}
        </CardBody>
      </Card>

      <Can permission="satellites.manage">
        <OrbitUpload api={api} onStored={onReloadOverview} />
      </Can>
      <OrbitSatellites api={api} overview={overview} onChanged={onReloadOverview} />
    </div>
  );
}
