// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { api as applicationApi, socket as applicationSocket } from '../../api';
import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { BackupApi } from '../../api/backup';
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
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import {
  AdvancedOnly,
  AdvancedScreenBanner,
  fieldShown,
  sectionShown,
  UNLISTED_SECTIONS,
  useInterfaceMode,
} from '../../shared/interfaceMode';
import type { EnhancedProductsApi } from '../../api/enhancedProducts';
import { useCan } from '../../app/permissions';
import { EnhancedProductsPanel } from './EnhancedProductsPanel';
import { InterfacePreferencesPicker } from './InterfacePreferencesPicker';
import { LayoutStylePicker } from './LayoutStylePicker';
import { MetricsHistoryPanel } from './MetricsHistoryPanel';
import { MissingBuiltInRules } from './MissingBuiltInRules';
import { PublicGalleryPanel } from './PublicGalleryPanel';
import { WatermarkPanel, type WatermarkPanelApi } from './WatermarkPanel';
import { ActionsHostContext } from './actionsHost';
import { keptHidden } from './fieldModel';
import { BackupPanel } from './backup/BackupPanel';
import { RetentionMoved } from './RetentionMoved';
import { SimpleRetentionPanel } from './SimpleRetentionPanel';
import { RECEPTION_SECTION } from './receptionMode';
import { SectionForm, type FieldPanels, type SectionApi } from './SectionForm';
import { SimpleReceptionSetup, type SimpleSetupApi } from './SimpleReceptionSetup';

/** `storage.keepOnlyImages` in the settings the page holds (task 255). */
function keepsOnlyImages(settings: Record<string, unknown>): boolean {
  const storage = settings['storage'];
  return typeof storage === 'object' && storage !== null && (storage as Record<string, unknown>)['keepOnlyImages'] === true;
}

export type ConfigurationApi = SectionApi &
  SimpleSetupApi &
  Pick<ApiClient, 'getConfig' | 'getConfigSchema' | 'getRestartCapability' | 'requestRestart'> &
  Partial<Pick<ApiClient, 'getProductFacets' | 'getMetricsSeries'>>;

/**
 * The Configuration module: one page per section of the schema. A section with no editable field
 * says `Not Implemented`; the others show the form generated from the metadata. Saved changes that
 * need a restart are listed, with the restart action when the platform offers one.
 */
export function ConfigurationPage({
  api = applicationApi,
  socket = applicationSocket,
  retention,
  backups,
  enhancedProducts,
  watermark,
  initialSection,
  newReception = false,
}: {
  readonly api?: ConfigurationApi;
  /** The retention resources of the Storage section (task 171); the application's by default. */
  readonly retention?: RetentionApi | undefined;
  /** The backup resources of the Storage section (task 030); the application's by default. */
  readonly backups?: BackupApi | undefined;
  /** The automatic enhanced products resources of the Images section (task 249); the application's by default. */
  readonly enhancedProducts?: EnhancedProductsApi | undefined;
  /** The watermark editor resources of the Images section (task 396); the application's by default. */
  readonly watermark?: WatermarkPanelApi | undefined;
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
  // The interface mode (ADR-026) decides which sections are listed. A link to a section the mode
  // hides (a deep link) opens it under the "Advanced screen" banner, without changing the mode;
  // the "New reception" link of the Pipeline Manager opens the simple setup in the Simple mode.
  const { mode, setMode } = useInterfaceMode();
  const [chosen, setCurrent] = useState<string | null>(() => {
    if (initialSection === undefined) return null;
    if (newReception && initialSection === 'pipelines' && mode === 'simple') return RECEPTION_SECTION;
    return UNLISTED_SECTIONS.includes(initialSection) ? null : initialSection;
  });
  const [saved, setSaved] = useState<{ readonly document: ConfigDocument; readonly of: ConfigDocument } | null>(null);
  const [conflict, setConflict] = useState(false);
  const [confirmRestart, setConfirmRestart] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [restartError, setRestartError] = useState(false);
  const mayRestart = useCan('system.restart');
  // The Save bar at the end of the card (see `FormActions`).
  const [actionsHost, setActionsHost] = useState<HTMLElement | null>(null);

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
  // The simple setup is listed before the SDR section; each section is listed when the mode shows
  // it, and the open one always is.
  const candidates = sections
    .filter((section) => !UNLISTED_SECTIONS.includes(section))
    .flatMap((section) => (section === 'sdr' ? [RECEPTION_SECTION, section] : [section]));
  const listed = candidates.filter((section) => sectionShown(mode, section));
  const current = chosen ?? listed[0] ?? 'general';
  const visibleSections = candidates.filter((section) => sectionShown(mode, section) || section === current);
  const currentShown = sectionShown(mode, current);
  const fields = allFields.filter((field) => field.key.startsWith(`${current}.`));
  // The public gallery is edited inside the Images form, so the page's Save stores it (task 390).
  const galleryPanels: FieldPanels = {
    'images.publicGallery': ({ value, onChange, error, details }) => (
      <AdvancedOnly panel="publicGallery">
        <PublicGalleryPanel api={api} settings={document.settings} value={value} onChange={onChange} error={error} details={details} />
      </AdvancedOnly>
    ),
    // The watermark is edited inside the same form (task 396), so the one Save stores it with the gallery.
    'images.watermark': ({ value, onChange, error }) => (
      <AdvancedOnly panel="watermark">
        <WatermarkPanel api={watermark} value={value} onChange={onChange} error={error} />
      </AdvancedOnly>
    ),
    // The metrics history (task 406): when it reaches the SD card and how long it is kept.
    // Monitoring is an advanced section: opened from its address in the Simple mode, it shows its panel
    // under the banner like every advanced screen.
    'monitoring.metricsHistory': ({ value, onChange, error }) => {
      const panel = <MetricsHistoryPanel api={api} value={value} onChange={onChange} error={error} />;
      return currentShown ? <AdvancedOnly panel="metricsHistory">{panel}</AdvancedOnly> : panel;
    },
  };
  // In a section of the Simple mode, its advanced options are kept and saved but not shown.
  const hiddenFields = currentShown
    ? fields.filter((field) => !fieldShown(mode, field.key) && !keptHidden(field)).length
    : 0;

  // Several sections can be saved one after the other (the simple setup): each result builds on the last.
  const onSaved = (result: ConfigSaved, values: Record<string, unknown>, section: string) => {
    const base = config.data;
    if (base === null) return;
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

  const nameLimit = allFields.find((field) => field.key === 'pipelines.instances')?.maxLength ?? null;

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

  const canRestart = restart.data?.available === true && mayRestart;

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
            setCurrent(section);
          }}
        />
        <Card>
          <CardHeader title={t(`configuration.section.${current}` as TranslationKey)} />
          <CardBody>
            <ActionsHostContext.Provider value={actionsHost}>
            {!currentShown && <AdvancedScreenBanner />}
            {current === 'general' && (
              <AdvancedOnly panel="interfaceMode">
                <InterfaceModeSwitch />
              </AdvancedOnly>
            )}
            {current === 'general' && <InterfacePreferencesPicker />}
            {current === 'general' && (
              <AdvancedOnly panel="layoutStyle">
                <LayoutStylePicker />
              </AdvancedOnly>
            )}
            {mode === 'simple' && current === 'sdr' && (
              <Alert tone="info" title={t('interfaceMode.receptionGuideTitle')}>
                <p>{t('interfaceMode.receptionGuideText')}</p>
                <Button
                  onClick={() => {
                    setCurrent(RECEPTION_SECTION);
                  }}
                >
                  {t('interfaceMode.receptionGuideAction')}
                </Button>
              </Alert>
            )}
            {hiddenFields > 0 && (
              <p className="field-help advanced-hint">{t('interfaceMode.hiddenOptions', { count: hiddenFields })}</p>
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
                  setMode('advanced');
                  // The receptions are edited in the Pipeline Manager: the link of the row opens it.
                  if (!UNLISTED_SECTIONS.includes(section)) setCurrent(section);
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
                shown={currentShown ? (key) => fieldShown(mode, key) : undefined}
                panels={galleryPanels}
                onSaved={(result, values) => {
                  onSaved(result, values, current);
                }}
                onConflict={() => {
                  setConflict(true);
                }}
              />
            )}
            {current === 'storage' && mode === 'simple' && (
              <SimpleRetentionPanel
                api={retention}
                onChanged={reload}
                keepOnlyImages={keepsOnlyImages(document.settings)}
              />
            )}
            {current === 'storage' && (
              <AdvancedOnly panel="retention" hint={t('interfaceMode.retentionHint')}>
                <RetentionMoved />
              </AdvancedOnly>
            )}
            {current === 'storage' && <BackupPanel api={backups} />}
            {current === 'images' && <MissingBuiltInRules api={enhancedProducts} />}
            {current === 'images' && (
              <AdvancedOnly panel="enhancedProducts">
                <EnhancedProductsPanel api={enhancedProducts} />
              </AdvancedOnly>
            )}
            </ActionsHostContext.Provider>
            <div ref={setActionsHost} className="config-actions" />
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

/**
 * The only switch of the interface mode (ADR-026): off is the Simple mode, on the Advanced one. It
 * changes what the screens show, never a setting, and applies at once to the whole interface.
 */
function InterfaceModeSwitch() {
  const { t } = useI18n();
  const { mode, setMode } = useInterfaceMode();
  return (
    <div className="mode-switch">
      <Switch
        label={t('interfaceMode.switch')}
        help={t('interfaceMode.help')}
        checked={mode === 'advanced'}
        onChange={(event) => {
          setMode(event.target.checked ? 'advanced' : 'simple');
        }}
      />
    </div>
  );
}
