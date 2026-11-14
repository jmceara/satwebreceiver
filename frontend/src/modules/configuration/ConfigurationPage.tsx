// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { api as applicationApi, socket as applicationSocket } from '../../api';
import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { ConfigDocument, ConfigSaved } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { SectionNav } from '../../components/SectionNav';
import { StateBadge } from '../../components/StateBadge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { SectionForm, type SectionApi } from './SectionForm';

export type ConfigurationApi = SectionApi &
  Pick<ApiClient, 'getConfig' | 'getConfigSchema' | 'getRestartCapability' | 'requestRestart'>;

/**
 * The Configuration module: one page per section of the schema. A section with no editable field
 * says `Not Implemented`; the others show the form generated from the metadata. Saved changes that
 * need a restart are listed, with the restart action when the platform offers one.
 */
export function ConfigurationPage({
  api = applicationApi,
  socket = applicationSocket,
  initialSection,
  newReception = false,
}: {
  readonly api?: ConfigurationApi;
  readonly socket?: Pick<SocketClient, 'subscribe'>;
  /** The section to open first (the Pipeline Manager sends the operator to `pipelines`). */
  readonly initialSection?: string | undefined;
  /** Open the form of a new pipeline instance on arrival ("New reception"). */
  readonly newReception?: boolean | undefined;
}) {
  const { t } = useI18n();
  const loadSchema = useCallback((signal: AbortSignal) => api.getConfigSchema({ signal }), [api]);
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadRestart = useCallback((signal: AbortSignal) => api.getRestartCapability({ signal }), [api]);
  const schema = useRequest(loadSchema);
  const config = useRequest(loadConfig);
  const restart = useRequest(loadRestart);
  const [current, setCurrent] = useState(initialSection ?? 'general');
  const [openNew, setOpenNew] = useState(newReception);
  const [saved, setSaved] = useState<{ readonly document: ConfigDocument; readonly of: ConfigDocument } | null>(null);
  const [conflict, setConflict] = useState(false);
  const [confirmRestart, setConfirmRestart] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [restartError, setRestartError] = useState(false);

  const header = <PageHeader title={t('modules.configuration')} />;
  if (schema.data === null || config.data === null) {
    const failure = schema.status === 'error' ? schema : config.status === 'error' ? config : null;
    return (
      <>
        {header}
        {failure === null ? (
          <LoadingIndicator />
        ) : (
          <ErrorBlock
            error={failure.error}
            onRetry={() => {
              schema.reload();
              config.reload();
            }}
          />
        )}
      </>
    );
  }

  // The document of the last save replaces the one read, until the page is read again.
  const document = saved !== null && saved.of === config.data ? saved.document : config.data;
  const { sections } = schema.data;
  const { fields: allFields } = schema.data;
  const fields = allFields.filter((field) => field.key.startsWith(`${current}.`));

  const onSaved = (result: ConfigSaved, values: Record<string, unknown>) => {
    const base = config.data;
    if (base === null) return;
    setOpenNew(false);
    setSaved({
      of: base,
      document: {
        revision: result.revision,
        restartPending: result.restartPending,
        settings: { ...document.settings, [current]: values },
      },
    });
  };

  const reload = () => {
    setConflict(false);
    setSaved(null);
    config.reload();
  };

  const doRestart = async () => {
    setConfirmRestart(false);
    setRestarting(true);
    setRestartError(false);
    try {
      await api.requestRestart();
    } catch {
      setRestarting(false);
      setRestartError(true);
    }
  };

  const canRestart = restart.data?.available === true;

  return (
    <>
      {header}
      {document.restartPending.length > 0 && (
        <Alert tone="attention" title={t('configuration.restartPendingTitle')}>
          <p>{t('configuration.restartPendingText')}</p>
          <ul>
            {document.restartPending.map((key) => (
              <li key={key}>{t(`configLabel.${key}` as TranslationKey)}</li>
            ))}
          </ul>
          {canRestart ? (
            <Button
              variant="secondary"
              disabled={restarting}
              onClick={() => {
                setConfirmRestart(true);
              }}
            >
              {restarting ? t('configuration.restarting') : t('configuration.restart')}
            </Button>
          ) : (
            <p>{t('configuration.restartUnavailable')}</p>
          )}
          {restartError && <p role="alert">{t('configuration.restartFailed')}</p>}
        </Alert>
      )}
      {conflict && (
        <Alert tone="error" title={t('configuration.conflictTitle')}>
          <p>{t('configuration.conflictText')}</p>
          <Button variant="secondary" onClick={reload}>
            {t('configuration.reload')}
          </Button>
        </Alert>
      )}
      <div className="config-layout">
        <SectionNav
          label={t('configuration.sections')}
          items={sections.map((section) => ({
            id: section,
            label: t(`configuration.section.${section}` as TranslationKey),
          }))}
          current={current}
          onSelect={(section) => {
            setOpenNew(false);
            setCurrent(section);
          }}
        />
        <Card>
          <CardHeader title={t(`configuration.section.${current}` as TranslationKey)} />
          <CardBody>
            {fields.length === 0 ? (
              <div className="dashboard-block">
                <StateBadge state="Not Implemented" />
                <p>{t('configuration.noOptions')}</p>
              </div>
            ) : (
              <SectionForm
                key={`${current}-${document.revision}`}
                section={current}
                fields={fields}
                settings={document.settings}
                revision={document.revision}
                api={api}
                socket={socket}
                newReception={openNew && current === 'pipelines'}
                onSaved={onSaved}
                onConflict={() => {
                  setConflict(true);
                }}
              />
            )}
          </CardBody>
        </Card>
      </div>
      <ConfirmDialog
        open={confirmRestart}
        title={t('configuration.restartConfirmTitle')}
        message={t('configuration.restartConfirmText')}
        confirmLabel={t('configuration.restart')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setConfirmRestart(false);
        }}
        onConfirm={() => void doRestart()}
      />
    </>
  );
}
