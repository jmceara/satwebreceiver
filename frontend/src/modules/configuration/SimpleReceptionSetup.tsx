// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState, type ReactNode } from 'react';
import { Link, useInRouterContext } from 'react-router';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import type { SocketClient } from '../../api/socket';
import type { ConfigSaved, PipelineSummary, PluginMetadata, SdrCapabilities, SdrDevice } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { StateBadge } from '../../components/StateBadge';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { isActive } from '../pipeline-manager/parameters';
import { presentPipelineError } from '../pipeline-manager/presentError';
import { PipelineStateBadge } from '../pipeline-manager/PipelineState';
import { usePipelines } from '../pipeline-manager/usePipelines';
import { SdrDeviceList } from '../sdr/SdrDeviceList';
import { useSdrDevices, type SdrDeviceServices } from '../sdr/useSdrDevices';
import { DEFAULT_NAME_LENGTH } from './pipelineInstances';
import { issueMessage } from './issueMessage';
import {
  derive,
  receiverBlock,
  receptionsOf,
  satelliteChoices,
  unsupportedDrivers,
  type Derived,
  type Refusal,
  type SatelliteChoice,
} from './simpleSetup';
import { entryFromJson, type EntriesJson } from './sdrEntry';
import { useCapabilities } from './SdrDevicesEditor';

/** What the simple setup needs from the application. */
export type SimpleSetupApi = SdrDeviceServices['api'] &
  Pick<
    ApiClient,
    | 'getPlugins'
    | 'getPlugin'
    | 'getSatellites'
    | 'getPipelines'
    | 'commandPipeline'
    | 'saveConfigSection'
  >;

interface SimpleReceptionSetupProps {
  readonly api: SimpleSetupApi;
  readonly socket: Pick<SocketClient, 'subscribe'>;
  /** The document the server sent. */
  readonly settings: Record<string, unknown>;
  /** Revision of that document: a save is refused when someone else saved since. */
  readonly revision: string;
  /** The longest name the server accepts for a reception. */
  readonly nameMaxLength: number | null;
  /** A section was saved: the page replaces its copy of the document. */
  readonly onSaved: (saved: ConfigSaved, values: Record<string, unknown>, section: string) => void;
  /** The server refused a save because the document changed meanwhile. */
  readonly onConflict: () => void;
  /** Opens the advanced editor of a section (the reception is edited there). */
  readonly onOpenAdvanced: (section: 'sdr' | 'pipelines') => void;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** One section of the document as an object (empty when absent). */
function sectionOf(settings: Record<string, unknown>, name: string): Record<string, unknown> {
  const section = settings[name];
  return isRecord(section) ? section : {};
}

/** The plugins that can run, with the metadata each declares. */
export function usePluginMetadata(api: Pick<ApiClient, 'getPlugins' | 'getPlugin'>) {
  const load = useCallback(
    async (signal: AbortSignal): Promise<PluginMetadata[]> => {
      const list = await api.getPlugins({ signal });
      const usable = list.plugins.filter(
        (plugin) => plugin.id !== null && (plugin.state === 'available' || plugin.state === 'running'),
      );
      const details = await Promise.all(usable.map((plugin) => api.getPlugin(plugin.id as string, { signal })));
      return details.flatMap((detail) => (detail.metadata === null ? [] : [detail.metadata]));
    },
    [api],
  );
  return useRequest(load);
}

/** Where a problem of the server belongs in the simple setup. */
type Step = 'receiver' | 'satellite' | 'folder' | 'general';

function stepOf(path: string): Step {
  if (path.startsWith('storage.')) return 'folder';
  if (path.startsWith('sdr.')) return 'receiver';
  if (path.startsWith('pipelines.')) return 'satellite';
  return 'general';
}

/**
 * The simple reception setup (ADR-023, task 234): the receiver, the satellite and the folder of
 * the products are asked; the plugin, the pipeline, the name, the sample rate, the gain and the
 * rest are derived (`simpleSetup.ts`) and shown before the operator confirms. It saves through the
 * same endpoints as the advanced editors, adds no rule of its own, and shows the problems of the
 * server on the step that caused them. The list below shows the receptions with their live state.
 */
export function SimpleReceptionSetup({
  api,
  socket,
  settings,
  revision,
  nameMaxLength,
  onSaved,
  onConflict,
  onOpenAdvanced,
}: SimpleReceptionSetupProps) {
  const { t, formatDateTime } = useI18n();
  const devices = useSdrDevices({ api, socket });
  const plugins = usePluginMetadata(api);
  const loadSatellites = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const satellites = useRequest(loadSatellites);
  const pipelines = usePipelines({ api, socket });

  const storage = sectionOf(settings, 'storage');
  const currentFolder = typeof storage['productsDir'] === 'string' ? storage['productsDir'] : 'products';
  const sdr = sectionOf(settings, 'sdr');
  const entries: EntriesJson = isRecord(sdr['devices']) ? sdr['devices'] : {};
  const pipelinesSection = sectionOf(settings, 'pipelines');
  const instances: Record<string, unknown> = isRecord(pipelinesSection['instances']) ? pipelinesSection['instances'] : {};

  const [deviceId, setDeviceId] = useState<string | null>(null);
  const [satelliteId, setSatelliteId] = useState('');
  const [folder, setFolder] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [problems, setProblems] = useState<Partial<Record<Step, string>>>({});
  const [partly, setPartly] = useState(false);
  const [created, setCreated] = useState<string | null>(null);

  const folderText = folder ?? currentFolder;
  const clearProblem = (step: Step) => {
    setProblems((current) => ({ ...current, [step]: undefined }));
  };

  const list = devices.status === 'ready' ? devices.list : null;
  const detected = (list?.devices ?? []).filter((device) => device.detected && device.driver !== 'file');
  const device = detected.find((candidate) => candidate.id === deviceId) ?? null;
  const missing = unsupportedDrivers(list?.drivers ?? []).filter(
    (driver) => driver.id !== 'file' && driver.id !== 'simulated',
  );

  const choices: SatelliteChoice[] =
    plugins.status === 'success' && satellites.status === 'success'
      ? satelliteChoices(satellites.data.profiles, plugins.data)
      : [];
  const choice = choices.find((candidate) => candidate.view.profile.id === satelliteId) ?? null;

  /** Saves the sections the choice needs, in order, each with the revision the previous one returned. */
  const save = async (derived: Derived) => {
    setSaving(true);
    setProblems({});
    setPartly(false);
    let current = revision;
    let wrote = false;
    const put = async (section: string, values: Record<string, unknown>) => {
      const saved = await api.saveConfigSection(section, values, current);
      current = saved.revision;
      wrote = true;
      onSaved(saved, values, section);
    };
    try {
      const productsDir = folderText.trim();
      if (productsDir !== currentFolder) await put('storage', { ...storage, productsDir });
      if (derived.devices !== null) await put('sdr', { ...sdr, devices: derived.devices });
      await put('pipelines', { ...pipelinesSection, instances: { ...instances, [derived.name]: derived.instance } });
      setCreated(derived.name);
      setDeviceId(null);
      setSatelliteId('');
      setFolder(null);
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        onConflict();
      } else if (isApiClientError(error) && error.fields.length > 0) {
        const next: Partial<Record<Step, string>> = {};
        for (const field of error.fields) {
          next[stepOf(field.field)] ??= issueMessage({ code: field.code }, t, field.message);
        }
        setProblems(next);
      } else {
        setProblems({ general: isApiClientError(error) ? error.message : t('configuration.saveFailed') });
      }
      setPartly(wrote);
    } finally {
      setSaving(false);
    }
  };

  const selected = choice === null ? null : choice.view.profile.status.value;

  return (
    <div className="simple-setup">
      <p className="field-help">{t('configuration.simple.intro')}</p>
      {created !== null && (
        <Alert tone="success">
          <p>{t('configuration.simple.saved', { name: created })}</p>
          <CreatedState name={created} pipelines={pipelines} />
        </Alert>
      )}
      {partly && <Alert tone="attention">{t('configuration.simple.partlySaved')}</Alert>}
      {problems.general !== undefined && (
        <Alert tone="error" title={t('configuration.notSaved')}>
          {problems.general}
        </Alert>
      )}

      <section className="simple-step" aria-labelledby="simple-receiver-title">
        <h3 id="simple-receiver-title" className="sdr-heading">
          {t('configuration.simple.receiverTitle')}
        </h3>
        <p className="field-help">{t('configuration.simple.receiverHelp')}</p>
        {devices.status === 'loading' && <LoadingIndicator />}
        {devices.status === 'error' && <ErrorBlock error={devices.error} onRetry={devices.reload} />}
        {devices.status === 'ready' && (
          <SdrDeviceList
            devices={detected}
            refreshing={devices.refreshing}
            outcome={devices.outcome}
            onRefresh={devices.refresh}
            lastScan={
              list?.lastScan === null || list === null
                ? null
                : Number.isNaN(new Date(list.lastScan).getTime())
                  ? list.lastScan
                  : formatDateTime(new Date(list.lastScan), 'utc')
            }
            actions={(candidate) => (
              <ReceiverAction
                device={candidate}
                chosen={candidate.id === deviceId}
                block={receiverBlock(candidate, list?.drivers ?? [])}
                onChoose={() => {
                  setDeviceId(candidate.id);
                  setCreated(null);
                  clearProblem('receiver');
                }}
              />
            )}
          />
        )}
        {missing.length > 0 && (
          <Alert tone="info" title={t('configuration.simple.missingDriversTitle')}>
            <p>{t('configuration.simple.missingDriversText', { drivers: missing.map((driver) => driver.id).join(', ') })}</p>
            <ul className="sdr-facts">
              {missing.map((driver) => (
                <li key={driver.id}>
                  <code>{driver.id}</code> <StateBadge state="Unsupported" />
                </li>
              ))}
            </ul>
          </Alert>
        )}
        {problems.receiver !== undefined && <p className="field-error">{problems.receiver}</p>}
      </section>

      <section className="simple-step" aria-labelledby="simple-satellite-title">
        <h3 id="simple-satellite-title" className="sdr-heading">
          {t('configuration.simple.satelliteTitle')}
        </h3>
        {(plugins.status === 'loading' || satellites.status === 'loading') && <LoadingIndicator />}
        {plugins.status === 'error' && <ErrorBlock error={plugins.error} onRetry={plugins.reload} />}
        {satellites.status === 'error' && <ErrorBlock error={satellites.error} onRetry={satellites.reload} />}
        {plugins.status === 'success' && satellites.status === 'success' &&
          (choices.length === 0 ? (
            <Alert tone="attention">{t('configuration.simple.noSatellites')}</Alert>
          ) : (
            <Field
              label={t('configuration.simple.satelliteLabel')}
              help={t('configuration.simple.satelliteHelp')}
              error={problems.satellite}
            >
              {(control) => (
                <Select
                  {...control}
                  value={satelliteId}
                  onChange={(event) => {
                    setSatelliteId(event.target.value);
                    setCreated(null);
                    clearProblem('satellite');
                  }}
                >
                  <option value="">{t('configuration.simple.chooseSatellite')}</option>
                  {choices.map(({ view }) => {
                    const status = t(`satellites.status.${view.profile.status.value}` as TranslationKey);
                    return (
                      <option key={view.profile.id} value={view.profile.id}>
                        {t(
                          view.profile.synthetic
                            ? 'configuration.simple.satelliteOptionSynthetic'
                            : 'configuration.simple.satelliteOption',
                          { name: view.profile.name, status },
                        )}
                      </option>
                    );
                  })}
                </Select>
              )}
            </Field>
          ))}
        {selected !== null && selected !== 'transmitting' && (
          <Alert tone="attention">
            {t('configuration.simple.notTransmitting', { status: t(`satellites.status.${selected}` as TranslationKey) })}
          </Alert>
        )}
      </section>

      <section className="simple-step" aria-labelledby="simple-folder-title">
        <h3 id="simple-folder-title" className="sdr-heading">
          {t('configuration.simple.folderTitle')}
        </h3>
        <Field
          label={t('configLabel.storage.productsDir')}
          help={t('config.storage.productsDir')}
          error={problems.folder}
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              value={folderText}
              onChange={(event) => {
                setFolder(event.target.value);
                clearProblem('folder');
              }}
            />
          )}
        </Field>
      </section>

      {device !== null && choice !== null && (
        <Summary
          key={`${device.id}/${choice.view.profile.id}`}
          api={api}
          device={device}
          choice={choice}
          entries={entries}
          instanceNames={Object.keys(instances)}
          nameMaxLength={nameMaxLength ?? DEFAULT_NAME_LENGTH}
          folder={folderText.trim()}
          saving={saving}
          onConfirm={(derived) => void save(derived)}
        />
      )}

      <Receptions
        api={api}
        pipelines={pipelines}
        instances={instances}
        onRemove={async (name) => {
          const values = {
            ...pipelinesSection,
            instances: Object.fromEntries(Object.entries(instances).filter(([key]) => key !== name)),
          };
          try {
            const saved = await api.saveConfigSection('pipelines', values, revision);
            onSaved(saved, values, 'pipelines');
            return null;
          } catch (error) {
            if (isApiClientError(error) && error.errorClass === 'conflict') {
              onConflict();
              return null;
            }
            return isApiClientError(error) ? error.message : t('configuration.saveFailed');
          }
        }}
        onOpenAdvanced={onOpenAdvanced}
      />
    </div>
  );
}

/** The state of the reception just saved, live. */
function CreatedState({ name, pipelines }: { readonly name: string; readonly pipelines: ReturnType<typeof usePipelines> }) {
  const { t } = useI18n();
  const summary = pipelines.status === 'ready' ? pipelines.list.instances.find((instance) => instance.name === name) : undefined;
  if (summary === undefined) return null;
  return (
    <p>
      {t('configuration.simple.savedState', { name })} <PipelineStateBadge state={summary.state} />
    </p>
  );
}

/** The button of a receiver card, or the reason it cannot be chosen. */
function ReceiverAction({
  device,
  chosen,
  block,
  onChoose,
}: {
  readonly device: SdrDevice;
  readonly chosen: boolean;
  readonly block: ReturnType<typeof receiverBlock>;
  readonly onChoose: () => void;
}) {
  const { t } = useI18n();
  const name = device.model ?? device.id;
  if (block !== null) {
    const text =
      block.kind === 'driver'
        ? t('configuration.simple.blocked.driver')
        : block.kind === 'notDetected'
          ? t('configuration.simple.blocked.notDetected')
          : block.kind === 'error'
            ? t('configuration.simple.blocked.error')
            : block.pipeline === null
              ? t('configuration.simple.blocked.inUseUnknown')
              : t('configuration.simple.blocked.inUse', { pipeline: block.pipeline });
    return (
      <>
        {block.kind === 'driver' && <StateBadge state={block.state} />}
        <span className="field-help">{text}</span>
        <Button disabled aria-label={t('configuration.simple.chooseNamed', { name })}>
          {t('configuration.simple.useReceiver')}
        </Button>
      </>
    );
  }
  return (
    <Button
      variant={chosen ? 'primary' : 'secondary'}
      aria-pressed={chosen}
      aria-label={t('configuration.simple.chooseNamed', { name })}
      onClick={onChoose}
    >
      {chosen ? t('configuration.simple.chosenReceiver') : t('configuration.simple.useReceiver')}
    </Button>
  );
}

/** The text of a refusal, with the numbers. */
function useRefusalText(): (refusal: Refusal) => string {
  const { t, formatNumber } = useI18n();
  const mhz = (hertz: number) => formatNumber(hertz / 1e6, { maximumFractionDigits: 3 });
  const msps = (rate: number) => formatNumber(rate / 1e6, { maximumFractionDigits: 3 });
  return (refusal) => {
    switch (refusal.kind) {
      case 'capabilitiesUnknown':
        return t('configuration.simple.capabilitiesFailed');
      case 'noPipeline':
        return t('configuration.simple.refusal.noPipeline');
      case 'noTransmission':
        return t('configuration.simple.refusal.noTransmission', { protocol: refusal.protocol });
      case 'sampleRate':
        return refusal.highest === null
          ? t('configuration.simple.refusal.sampleRateNone', { required: msps(refusal.required) })
          : t('configuration.simple.refusal.sampleRate', { highest: msps(refusal.highest), required: msps(refusal.required) });
      case 'bandwidth':
        return t('configuration.simple.refusal.bandwidth', { highest: mhz(refusal.highest), required: mhz(refusal.required) });
      case 'frequency':
        return refusal.lowest === null || refusal.highest === null
          ? t('configuration.simple.refusal.frequencyUnknown', { frequency: mhz(refusal.frequencyHz) })
          : t('configuration.simple.refusal.frequency', {
              lowest: mhz(refusal.lowest),
              highest: mhz(refusal.highest),
              frequency: mhz(refusal.frequencyHz),
            });
      case 'configuredSampleRate':
        return t('configuration.simple.refusal.configuredSampleRate', {
          configured: msps(refusal.configured),
          required: msps(refusal.required),
        });
      case 'configuredBandwidth':
        return t('configuration.simple.refusal.configuredBandwidth', {
          configured: mhz(refusal.configured),
          required: mhz(refusal.required),
        });
    }
  };
}

interface SummaryProps {
  readonly api: SimpleSetupApi;
  readonly device: SdrDevice;
  readonly choice: SatelliteChoice;
  readonly entries: EntriesJson;
  readonly instanceNames: readonly string[];
  readonly nameMaxLength: number;
  readonly folder: string;
  readonly saving: boolean;
  readonly onConfirm: (derived: Derived) => void;
}

/** The summary of what will be derived, the Bias-T switch and the confirm button. */
function Summary({ api, device, choice, entries, instanceNames, nameMaxLength, folder, saving, onConfirm }: SummaryProps) {
  const { t, formatNumber } = useI18n();
  const mega = (value: number) => formatNumber(value / 1e6, { maximumFractionDigits: 3 });
  const refusalText = useRefusalText();
  const canProbe = device.detected && device.availability.state === 'free';
  const capabilities = useCapabilities(api, device.id, canProbe);
  const answer = capabilities.view.status === 'ready' ? capabilities.view.answer.capabilities : null;
  const [biasTee, setBiasTee] = useState(() => entryFromJson(Object.hasOwn(entries, device.id) ? entries[device.id] : undefined).biasTee);
  const [confirmBias, setConfirmBias] = useState(false);

  const pipeline = choice.plugin.availablePipelines[0]?.id ?? '';
  const derivation = derive({
    device,
    capabilities: answer,
    entries,
    satellite: choice,
    pipeline,
    instanceNames,
    nameMaxLength,
    biasTee,
  });
  const loading = capabilities.view.status === 'loading' || capabilities.probing;
  const unreadable = capabilities.view.status === 'error';

  return (
    <section className="simple-step" aria-labelledby="simple-summary-title">
      <h3 id="simple-summary-title" className="sdr-heading">
        {t('configuration.simple.summaryTitle')}
      </h3>
      <p className="field-help">{t('configuration.simple.summaryIntro')}</p>
      {loading && (
        <div role="status">
          <LoadingIndicator />
          <p className="field-help">{t('configuration.simple.capabilitiesLoading')}</p>
        </div>
      )}
      {unreadable && <Alert tone="error">{t('configuration.simple.capabilitiesFailed')}</Alert>}
      {!loading && !unreadable && !derivation.ok && (
        <Alert tone="error" title={t('configuration.simple.refusal.title')}>
          {refusalText(derivation.refusal)}
        </Alert>
      )}
      {derivation.ok && (
        <dl className="simple-summary">
          <SummaryRow label={t('configuration.simple.summary.plugin')}>{choice.plugin.name}</SummaryRow>
          <SummaryRow label={t('configuration.simple.summary.pipeline')}>
            {choice.plugin.availablePipelines[0]?.name ?? derivation.value.pipeline}
          </SummaryRow>
          <SummaryRow label={t('configuration.simple.summary.name')}>
            <code>{derivation.value.name}</code>
          </SummaryRow>
          <SummaryRow label={t('configuration.simple.summary.satellite')}>{choice.view.profile.name}</SummaryRow>
          <SummaryRow label={t('configuration.simple.summary.receiver')}>
            {device.model ?? device.id}
            <span className="field-help">
              {t(
                derivation.value.receiverWritten === 'added'
                  ? 'configuration.simple.receiverAdded'
                  : derivation.value.receiverWritten === 'completed'
                    ? 'configuration.simple.receiverCompleted'
                    : 'configuration.simple.receiverKept',
                { name: device.id },
              )}
            </span>
          </SummaryRow>
          {derivation.value.frequencyHz !== null && (
            <SummaryRow label={t('configuration.simple.summary.frequency')}>
              {t('configuration.simple.frequencyValue', { value: mega(derivation.value.frequencyHz) })}
            </SummaryRow>
          )}
          {derivation.value.sampleRate !== null && (
            <SummaryRow label={t('configuration.simple.summary.sampleRate')}>
              {t('configuration.simple.sampleRateValue', { value: mega(derivation.value.sampleRate) })}
            </SummaryRow>
          )}
          {derivation.value.gain !== null && (
            <SummaryRow label={t('configuration.simple.summary.gain')}>
              <GainText gain={derivation.value.gain} />
              {derivation.value.receiverWritten !== 'unchanged' && (
                <span className="field-help">{t('configuration.simple.gainTunable')}</span>
              )}
            </SummaryRow>
          )}
          <SummaryRow label={t('configuration.simple.summary.autostart')}>{t('configuration.simple.summary.yes')}</SummaryRow>
          <SummaryRow label={t('configuration.simple.summary.folder')}>
            <code>{folder}</code>
          </SummaryRow>
        </dl>
      )}

      <BiasTee
        loading={loading}
        capabilities={answer}
        on={biasTee}
        onTurnOn={() => {
          setConfirmBias(true);
        }}
        onTurnOff={() => {
          setBiasTee(false);
        }}
      />

      <Can permission="config.change">
      <div className="form-actions">
        <Button
          variant="primary"
          disabled={saving || !derivation.ok || loading}
          onClick={() => {
            if (derivation.ok) onConfirm(derivation.value);
          }}
        >
          {saving ? t('configuration.simple.saving') : t('configuration.simple.confirm')}
        </Button>
      </div>
      </Can>

      <ConfirmDialog
        open={confirmBias}
        tone="danger"
        title={t('sdr.form.biasConfirmTitle')}
        message={
          <>
            <p>{t('sdr.form.biasConfirmText')}</p>
            <p>{t('sdr.form.biasConfirmCheck')}</p>
          </>
        }
        confirmLabel={t('sdr.form.biasConfirmYes')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setConfirmBias(false);
        }}
        onConfirm={() => {
          setConfirmBias(false);
          setBiasTee(true);
        }}
      />
    </section>
  );
}

function SummaryRow({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="simple-summary-row">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** The gain as a sentence. */
function GainText({ gain }: { readonly gain: NonNullable<Derived['gain']> }) {
  const { t, formatNumber } = useI18n();
  switch (gain.mode) {
    case 'overall':
      return gain.db === null ? (
        <>{t('configuration.simple.gainNone')}</>
      ) : (
        <>{t('configuration.simple.gainOverall', { db: formatNumber(gain.db, { maximumFractionDigits: 1 }) })}</>
      );
    case 'preset':
      return <>{t('configuration.simple.gainPreset', { name: gain.name, index: gain.index ?? 0 })}</>;
    case 'stages':
      return <>{t('configuration.simple.gainStages')}</>;
  }
}

/** The one switch of the simple setup that has a risk: off by default, with the warning of the SDR guide. */
function BiasTee({
  loading,
  capabilities,
  on,
  onTurnOn,
  onTurnOff,
}: {
  readonly loading: boolean;
  readonly capabilities: SdrCapabilities | null;
  readonly on: boolean;
  readonly onTurnOn: () => void;
  readonly onTurnOff: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="simple-bias">
      <h4 className="sdr-heading">{t('configuration.simple.bias.title')}</h4>
      {capabilities === null ? (
        <p className="sdr-unavailable">{loading ? t('configuration.simple.capabilitiesLoading') : t('configuration.simple.bias.unknown')}</p>
      ) : !capabilities.biasTee.supported ? (
        <p className="sdr-unavailable">{t('configuration.simple.bias.unsupported')}</p>
      ) : (
        <Switch
          label={t('configuration.simple.bias.switch')}
          help={t('configuration.simple.bias.help')}
          checked={on}
          onChange={(event) => {
            if (event.target.checked) onTurnOn();
            else onTurnOff();
          }}
        />
      )}
    </div>
  );
}

interface ReceptionsProps {
  readonly api: Pick<ApiClient, 'commandPipeline'>;
  readonly pipelines: ReturnType<typeof usePipelines>;
  readonly instances: Record<string, unknown>;
  /** Removes the reception from the document; the text of the problem, or `null` when it was saved. */
  readonly onRemove: (name: string) => Promise<string | null>;
  readonly onOpenAdvanced: (section: 'sdr' | 'pipelines') => void;
}

/** The receptions with their live state, and Start, Stop and Remove. */
function Receptions({ api, pipelines, instances, onRemove, onOpenAdvanced }: ReceptionsProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const [busy, setBusy] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [refused, setRefused] = useState<string | null>(null);

  const rows = receptionsOf(instances);
  const states = new Map<string, PipelineSummary>(
    pipelines.status === 'ready' ? pipelines.list.instances.map((instance) => [instance.name, instance]) : [],
  );

  const command = async (name: string, action: 'start' | 'stop') => {
    setBusy(name);
    setFailure(null);
    try {
      await api.commandPipeline(name, action);
    } catch (error) {
      setFailure(presentPipelineError(error, i18n));
    } finally {
      setBusy(null);
      if (pipelines.status === 'ready') pipelines.reload();
    }
  };

  const askRemove = (name: string) => {
    const state = states.get(name)?.state.name;
    if (state !== undefined && isActive(state)) {
      setRefused(name);
      return;
    }
    setRefused(null);
    setRemoving(name);
  };

  return (
    <section className="simple-step" aria-labelledby="simple-receptions-title">
      <h3 id="simple-receptions-title" className="sdr-heading">
        {t('configuration.simple.receptionsTitle')}
      </h3>
      {pipelines.status === 'error' && <ErrorBlock error={pipelines.error} onRetry={pipelines.reload} />}
      {refused !== null && (
        <Alert tone="attention" title={t('configuration.instances.removeRefusedTitle')}>
          {t('configuration.instances.removeRefused', { name: refused })}
        </Alert>
      )}
      {failure !== null && <Alert tone="error">{failure}</Alert>}
      {rows.length === 0 ? (
        <p className="sdr-unavailable">{t('configuration.simple.receptionsEmpty')}</p>
      ) : (
        <div className="playback-scroll">
          <table className="playback-table">
            <caption className="visually-hidden">{t('configuration.simple.caption')}</caption>
            <thead>
              <tr>
                <th scope="col">{t('configuration.simple.name')}</th>
                <th scope="col">{t('configuration.simple.satellite')}</th>
                <th scope="col">{t('configuration.simple.receiver')}</th>
                <th scope="col">{t('configuration.simple.state')}</th>
                <th scope="col">{t('configuration.simple.actions')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map(({ row, advancedOnly }) => {
                const summary = states.get(row.name);
                const active = summary !== undefined && isActive(summary.state.name);
                return (
                  <tr key={row.name}>
                    <th scope="row">
                      {row.name}
                      {advancedOnly && (
                        <span className="simple-advanced">
                          <Badge dot={false}>{t('configuration.simple.advancedOnly')}</Badge>
                          <OpenInPipelineManager
                            name={row.name}
                            onOpen={() => {
                              onOpenAdvanced('pipelines');
                            }}
                          />
                        </span>
                      )}
                    </th>
                    <td>{row.satellite === '' ? t('configuration.simple.noSatellite') : row.satellite}</td>
                    <td className="playback-path">{row.source === null ? '—' : row.source.id}</td>
                    <td>
                      {summary === undefined ? (
                        t('configuration.instances.notApplied')
                      ) : (
                        <>
                          <PipelineStateBadge state={summary.state} />
                          {summary.restartNeeded === true && <Badge tone="attention">{t('pipelines.restartNeeded')}</Badge>}
                        </>
                      )}
                    </td>
                    <td>
                      <div className="sdr-card-actions">
                        <Can permission="pipelines.control">
                        <Button
                          disabled={summary === undefined || active || busy === row.name}
                          aria-label={t('configuration.simple.startNamed', { name: row.name })}
                          onClick={() => void command(row.name, 'start')}
                        >
                          {t('configuration.simple.start')}
                        </Button>
                        <Button
                          disabled={summary === undefined || !active || busy === row.name}
                          aria-label={t('configuration.simple.stopNamed', { name: row.name })}
                          onClick={() => void command(row.name, 'stop')}
                        >
                          {t('configuration.simple.stop')}
                        </Button>
                        </Can>
                        <Can permission="config.change">
                        <Button
                          variant="danger"
                          aria-label={t('configuration.simple.removeNamed', { name: row.name })}
                          onClick={() => {
                            askRemove(row.name);
                          }}
                        >
                          {t('sdr.configured.remove')}
                        </Button>
                        </Can>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <ConfirmDialog
        open={removing !== null}
        title={t('configuration.instances.removeTitle')}
        message={t('configuration.instances.removeText', { name: removing ?? '' })}
        confirmLabel={t('sdr.configured.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => {
          const name = removing;
          setRemoving(null);
          if (name === null) return;
          void onRemove(name).then((problem) => {
            setFailure(problem);
          });
        }}
      />
    </section>
  );
}

/**
 * The link of a reception configured in the advanced mode: its Settings in the Pipeline Manager (task
 * 330), with the Advanced mode switched on, as before. A plain address serves where the page is shown alone.
 */
function OpenInPipelineManager({ name, onOpen }: { readonly name: string; readonly onOpen: () => void }) {
  const { t } = useI18n();
  const routed = useInRouterContext();
  const to = `/pipeline-manager/${encodeURIComponent(name)}/settings`;
  const props = {
    className: 'button button-ghost button-small',
    'aria-label': t('configuration.simple.openAdvancedNamed', { name }),
    onClick: onOpen,
  };
  return routed ? (
    <Link {...props} to={to}>
      {t('configuration.simple.openAdvanced')}
    </Link>
  ) : (
    <a {...props} href={to}>
      {t('configuration.simple.openAdvanced')}
    </a>
  );
}
