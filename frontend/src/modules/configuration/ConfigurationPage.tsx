// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { api as applicationApi, socket as applicationSocket } from '../../api';
import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { RetentionApi } from '../../api/retention';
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
import type { MonitorServices } from '../dashboard/useMonitor';
import { ColourImagesPanel } from './ColourImagesPanel';
import { RetentionPanel } from './RetentionPanel';
import { ADVANCED_SECTIONS, RECEPTION_SECTION, readMode, storeMode, type ReceptionMode } from './receptionMode';
import { SectionForm, type SectionApi } from './SectionForm';
import { SimpleReceptionSetup, type SimpleSetupApi } from './SimpleReceptionSetup';

export type ConfigurationApi = SectionApi &
  SimpleSetupApi &
  Pick<ApiClient, 'getConfig' | 'getConfigSchema' | 'getRestartCapability' | 'requestRestart'>;

/**
 * The Configuration module: one page per section of the schema. A section with no editable field
 * says `Not Implemented`; the others show the form generated from the metadata. Saved changes that
 * need a restart are listed, with the restart action when the platform offers one.
 */
export function ConfigurationPage({
  api = applicationApi,
  socket = applicationSocket,
  retention,
  monitor,
  initialSection,
  newReception = false,
}: {
  readonly api?: ConfigurationApi;
  /** The retention resources of the Storage section (task 171); the application's by default. */
  readonly retention?: RetentionApi | undefined;
  /** The monitoring the colour images panel reads its counters from; the application's by default. */
  readonly monitor?: MonitorServices | undefined;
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
  // The reception setup is simple by default and remembered per browser (ADR-023). A link to an
  // advanced section (a deep link) opens that editor for this visit without changing the
  // preference; the "New reception" link of the Pipeline Manager opens the simple setup.
  const [mode, setMode] = useState<ReceptionMode>(() => {
    const stored = readMode();
    if (initialSection === undefined || !ADVANCED_SECTIONS.includes(initialSection)) return stored;
    return newReception ? stored : 'advanced';
  });
  const [current, setCurrent] = useState(() => {
    if (initialSection === undefined) return 'general';
    return mode === 'simple' && ADVANCED_SECTIONS.includes(initialSection) ? RECEPTION_SECTION : initialSection;
  });
  const [openNew, setOpenNew] = useState(newReception && mode === 'advanced');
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

  // Several sections can be saved one after the other (the simple setup): each result builds on the last.
  const onSaved = (result: ConfigSaved, values: Record<string, unknown>, section: string) => {
    const base = config.data;
    if (base === null) return;
    setOpenNew(false);
    setSaved((previous) => {
      const latest = previous !== null && previous.of === base ? previous.document : base;
      return {
        of: base,
        document: {
          revision: result.revision,
          restartPending: result.restartPending,
          settings: { ...latest.settings, [section]: values },
        },
      };
    });
  };

  const chooseMode = (next: ReceptionMode) => {
    setMode(next);
    storeMode(next);
    setOpenNew(false);
    setCurrent(next === 'simple' ? RECEPTION_SECTION : 'sdr');
  };

  const nameLimit = allFields.find((field) => field.key === 'pipelines.instances')?.maxLength ?? null;
  const visibleSections = sections.flatMap((section) => {
    if (mode === 'simple') {
      if (section === 'sdr') return [RECEPTION_SECTION];
      if (section === 'pipelines') return [];
    }
    return [section];
  });
  const isReception = ADVANCED_SECTIONS.includes(current) || current === RECEPTION_SECTION;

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
          items={visibleSections.map((section) => ({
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
            {isReception && (
              <ModeSwitch
                mode={mode}
                onChoose={chooseMode}
              />
            )}
            {current === RECEPTION_SECTION ? (
              <SimpleReceptionSetup
                api={api}
                socket={socket}
                settings={document.settings}
                revision={document.revision}
                nameMaxLength={nameLimit}
                onSaved={onSaved}
                onConflict={() => {
                  setConflict(true);
                }}
                onOpenAdvanced={(section) => {
                  chooseMode('advanced');
                  setCurrent(section);
                }}
              />
            ) : fields.length === 0 ? (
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
                onSaved={(result, values) => {
                  onSaved(result, values, current);
                }}
                onConflict={() => {
                  setConflict(true);
                }}
              />
            )}
            {current === 'storage' && <RetentionPanel api={retention} onChanged={reload} />}
            {current === 'images' && <ColourImagesPanel settings={document.settings} monitor={monitor} />}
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

/** The Simple / Advanced switch of the reception setup (ADR-023). */
function ModeSwitch({ mode, onChoose }: { readonly mode: ReceptionMode; readonly onChoose: (mode: ReceptionMode) => void }) {
  const { t } = useI18n();
  return (
    <div className="mode-switch">
      <div role="group" aria-label={t('configuration.mode.label')} className="mode-switch-buttons">
        {(['simple', 'advanced'] as const).map((choice) => (
          <Button
            key={choice}
            variant={mode === choice ? 'primary' : 'secondary'}
            aria-pressed={mode === choice}
            onClick={() => {
              if (mode !== choice) onChoose(choice);
            }}
          >
            {t(`configuration.mode.${choice}`)}
          </Button>
        ))}
      </div>
      <p className="field-help">{t('configuration.mode.help')}</p>
    </div>
  );
}
