// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import { useConnection } from '../../api/connection';
import type { PipelineCommand, PipelineDetail, PipelineSummary, SdrDevice } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import {
  CollectionScreen,
  collectionPath,
  type CollectionItem,
  type ItemAction,
  type ItemAlertDescription,
  type ScreenDescription,
  type SectionBlock,
  type SettingValue,
} from '../../shared/collection';
import { editorOf, optionOf, valueAt } from '../configuration/fieldModel';
import { SAVED, refused, type SaveItem } from '../configuration/itemSave';
import {
  DEFAULT_NAME_LENGTH,
  duplicateRow,
  emptyRow,
  rowsFromJson,
  rowsToJson,
  type InstanceRow,
} from '../configuration/pipelineInstances';
import { ReceptionDialog } from '../configuration/ReceptionDialog';
import { useItemSave } from '../configuration/useItemSave';
import {
  overviewBlocks,
  historyBlock,
  receiverOf,
  receiverStateText,
  sourceNotReady,
  stagesBlock,
  startText,
  stateOf,
  timeText,
} from './instanceSections';
import {
  applyInstanceChanges,
  directParameterChanges,
  instanceSettingsGroups,
  placeInstanceProblems,
  settingStages,
  unknownStages,
  withNewPlugin,
  type InstanceSettingsInput,
} from './instanceSettings';
import { isActive } from './parameters';
import { lastErrorSummary, presentPipelineError } from './presentError';
import { type PipelineServices, usePipelines } from './usePipelines';

const APPLICATION_SERVICES: PipelineServices = { api, socket };

const MODULE = 'pipeline-manager';

/** A failure that belongs to one instance: a refused command or removal. */
interface Failure {
  readonly name: string;
  readonly title: string;
  readonly message: string;
}

/** The raw IQ files the document declares (`sdr.playbackFiles`): the sources a file instance can name. */
function playbackNamesOf(settings: Record<string, unknown>): string[] {
  const sdr = settings['sdr'];
  const files = typeof sdr === 'object' && sdr !== null ? (sdr as Record<string, unknown>)['playbackFiles'] : undefined;
  return typeof files === 'object' && files !== null && !Array.isArray(files) ? Object.keys(files) : [];
}

/** The metadata of one plugin (its pipelines, stages and satellites), kept with the plugin it was asked for. */
function usePluginOf(client: Pick<PipelineServices['api'], 'getPlugin'>, plugin: string) {
  const load = useCallback(
    async (signal: AbortSignal) =>
      plugin === '' ? null : { plugin, metadata: (await client.getPlugin(plugin, { signal })).metadata },
    [client, plugin],
  );
  return useRequest(load);
}

/**
 * The Pipeline Manager as a collection screen (task 330, ADR-038): the pipeline instances, each with
 * its state, how it starts, its receiver and satellite, its last error (with a link to the receiver
 * when the source is not ready) and the commands Start, Stop and Restart. The chosen instance shows
 * its Overview (with the flow), its Settings (the entry of `pipelines.instances` in the groups
 * Reception, Products and one per stage, saved for this instance alone), its Stages and its History.
 * *New reception* keeps its dialog. Nothing is listed for demonstration.
 */
export function PipelineManagerPage({ services = APPLICATION_SERVICES }: { readonly services?: PipelineServices }) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const params = useParams<{ item?: string }>();
  const [search, setSearch] = useSearchParams();
  const navigate = useNavigate();
  const toasts = useToast();
  const { api: client } = services;
  const pipelines = usePipelines(services);
  const connection = useConnection();
  const mayViewConfig = useCan('config.view');
  const mayChange = useCan('config.change');

  // The configuration the receptions are kept in, read only by an account that may see it.
  const loadSchema = useCallback(
    (signal: AbortSignal) => (mayViewConfig ? client.getConfigSchema({ signal }) : Promise.resolve(null)),
    [client, mayViewConfig],
  );
  const loadConfig = useCallback(
    (signal: AbortSignal) => (mayViewConfig ? client.getConfig({ signal }) : Promise.resolve(null)),
    [client, mayViewConfig],
  );
  const loadPlugins = useCallback((signal: AbortSignal) => client.getPlugins({ signal }), [client]);
  const loadDevices = useCallback((signal: AbortSignal) => client.getSdrDevices({ signal }), [client]);
  const loadSatellites = useCallback((signal: AbortSignal) => client.getSatellites({ signal }), [client]);
  const schema = useRequest(loadSchema);
  const config = useRequest(loadConfig);
  const plugins = useRequest(loadPlugins);
  const devices = useRequest(loadDevices);
  const satellites = useRequest(loadSatellites);

  const pipelineFields = (schema.data?.fields ?? []).filter((field) => field.key.startsWith('pipelines.'));
  const instancesField = pipelineFields.find((field) => editorOf(field) === 'pipelineInstances');
  const option = instancesField === undefined ? null : optionOf(instancesField);
  const settings = config.data?.settings ?? {};
  const configReady = config.data !== null && schema.data !== null && instancesField !== undefined;
  const rows: readonly InstanceRow[] = instancesField === undefined ? [] : rowsFromJson(valueAt(settings, instancesField));
  const playbackNames = playbackNamesOf(settings);
  const nameMaxLength = instancesField?.maxLength ?? DEFAULT_NAME_LENGTH;
  const full = instancesField?.maxItems != null && rows.length >= instancesField.maxItems;
  const { saveItem, dialog: saveDialog } = useItemSave({
    api: client,
    section: 'pipelines',
    fields: pipelineFields,
    settings,
    revision: config.data?.revision ?? '',
    onSaved: () => {
      config.reload();
    },
    onConflict: () => {
      config.reload();
    },
  });

  const list = pipelines.status === 'ready' ? pipelines.list.instances : [];
  const listed = new Set(list.map((instance) => instance.name));
  // Receptions saved and not yet in the list of the station follow the listed ones.
  const names = [...list.map((instance) => instance.name), ...rows.map((row) => row.name).filter((name) => !listed.has(name))];
  const chosenName = params.item ?? names[0] ?? null;
  const chosenSummary = list.find((instance) => instance.name === chosenName) ?? null;
  const chosenRow = rows.find((row) => row.name === chosenName) ?? null;

  // The detail of the chosen instance, read again when its state changes in the live list.
  const stateMark = chosenSummary === null ? null : JSON.stringify([chosenSummary.state, chosenSummary.lastError, chosenSummary.restartNeeded]);
  const loadDetail = useCallback(
    async (signal: AbortSignal) =>
      chosenSummary === null ? null : { name: chosenSummary.name, detail: await client.getPipeline(chosenSummary.name, { signal }) },
    // The mark makes the detail load again when the state of the instance changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [client, chosenSummary?.name, stateMark],
  );
  const detailRequest = useRequest(loadDetail);
  // The answer of a command or a parameter change, shown until the detail is read again.
  const [applied, setApplied] = useState<PipelineDetail | null>(null);
  const [seen, setSeen] = useState(detailRequest.data);
  if (seen !== detailRequest.data) {
    setSeen(detailRequest.data);
    setApplied(null);
  }
  const readDetail = detailRequest.data !== null && detailRequest.data.name === chosenName ? detailRequest.data.detail : null;
  const detail = applied !== null && applied.name === chosenName ? applied : readDetail;

  // The metadata of the chosen instance's plugin: its pipelines, stages and satellites.
  const chosenPlugin = chosenRow?.plugin ?? chosenSummary?.plugin ?? '';
  const metadataRequest = usePluginOf(client, chosenPlugin);
  const metadata = metadataRequest.data !== null && metadataRequest.data.plugin === chosenPlugin ? metadataRequest.data.metadata : null;

  const [pending, setPending] = useState<string | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [adding, setAdding] = useState<InstanceRow | null>(null);
  const [wantNew, setWantNew] = useState(() => search.get('new') === 'reception');
  const [removing, setRemoving] = useState<string | null>(null);

  const header = <PageHeader title={t('modules.pipelineManager')} subtitle={t('pipelines.intro')} />;
  if (pipelines.status !== 'ready') {
    return (
      <>
        {header}
        {pipelines.status === 'error' ? <ErrorBlock error={pipelines.error} onRetry={pipelines.reload} /> : <LoadingIndicator />}
      </>
    );
  }

  const deviceList: readonly SdrDevice[] | null = devices.data?.devices ?? null;
  const choicesReady = configReady && plugins.data !== null && devices.data !== null && satellites.data !== null;
  // "New reception" asked by the address (an old link of Configuration): the dialog opens once the lists are read.
  if (wantNew && choicesReady) {
    setWantNew(false);
    setSearch({}, { replace: true });
    if (!full) setAdding(emptyRow());
  }

  const reloadAll = () => {
    pipelines.reload();
    config.reload();
  };

  const run = async (name: string, command: PipelineCommand) => {
    setPending(name);
    setFailure(null);
    try {
      setApplied(await client.commandPipeline(name, command));
      toasts.notify({ role: 'success', message: t(`pipelines.done.${command}`) });
    } catch (error) {
      setFailure({ name, title: t('pipelines.commandFailed'), message: presentPipelineError(error, i18n) });
    } finally {
      setPending(null);
      pipelines.reload();
    }
  };

  const askRemove = (name: string, summary: PipelineSummary | null) => {
    if (summary !== null && isActive(summary.state.name)) {
      setFailure({ name, title: t('configuration.instances.removeRefusedTitle'), message: t('configuration.instances.removeRefused', { name }) });
      return;
    }
    setFailure(null);
    setRemoving(name);
  };

  const remove = async (name: string) => {
    if (option === null) return;
    const result = await saveItem({ [option]: rowsToJson(rows.filter((row) => row.name !== name)) });
    if (result.ok) {
      pipelines.reload();
      void navigate(collectionPath(MODULE));
      return;
    }
    if (!result.cancelled) setFailure({ name, title: t('configuration.notSaved'), message: result.message ?? t('configuration.saveFailed') });
  };

  const satelliteName = (id: string | null) =>
    id === null ? null : (satellites.data?.profiles.find((view) => view.profile.id === id)?.profile.name ?? null);

  /** The Settings of the chosen instance. */
  const settingsBlocks = (name: string, summary: PipelineSummary | null, row: InstanceRow | null): SectionBlock[] => {
    if (!mayViewConfig && detail === null) return [{ kind: 'text', text: t('pipelines.settings.cannotView') }];
    if (mayViewConfig && !configReady) {
      return [{ kind: 'text', text: config.status === 'error' || schema.status === 'error' ? t('pipelines.settings.failed') : t('pipelines.settings.loading') }];
    }
    if (row === null && detail === null) {
      return [{ kind: 'text', text: summary === null ? t('pipelines.settings.loading') : t('pipelines.loadingDetail') }];
    }
    const input: InstanceSettingsInput = {
      row: row ?? {
        name,
        plugin: summary?.plugin ?? '',
        pipeline: summary?.pipeline ?? '',
        source: null,
        satellite: summary?.satellite ?? '',
        parameters: {},
        texts: {},
        invalid: [],
        autostart: summary?.autostart ?? false,
        passGate: null,
      },
      plugins: plugins.data?.plugins ?? [],
      metadata,
      devices: (deviceList ?? []).filter((device) => device.configured || device.remote != null),
      playbackNames,
      satellites: satellites.data,
      detailStages: detail?.stages ?? null,
      valuesInEffect: row === null,
    };
    const stages = settingStages(input);
    const groups = instanceSettingsGroups(input, i18n);
    // Without the configuration, only the stage parameters of the running instance are shown, changed directly.
    const shownGroups =
      row !== null
        ? groups
        : groups
            .filter((group) => group.id !== 'reception')
            .map((group) => ({ ...group, fields: group.fields.filter((field) => field.option.startsWith('parameters.')) }))
            .filter((group) => group.fields.length > 0);
    const state = (applied?.name === name ? applied.state : summary?.state)?.name ?? 'Stopped';

    const save: SaveItem = async (input) => {
      const changes = input as Readonly<Record<string, SettingValue>>;
      setFailure(null);
      const direct = summary !== null && detail !== null ? directParameterChanges(stages, changes, state) : null;
      if (direct !== null && (row === null || !Object.keys(changes).some((key) => !key.startsWith('parameters.')))) {
        try {
          setApplied(await client.changePipelineParameters(name, direct));
          toasts.notify({ role: 'success', message: t('pipelines.saved') });
          return SAVED;
        } catch (error) {
          return refused(`${t('pipelines.saveFailed')}: ${presentPipelineError(error, i18n)}`);
        } finally {
          reloadAll();
        }
      }
      if (row === null || option === null) return refused(t('pipelines.settings.cannotView'));
      if (!mayChange) return refused(t('pipelines.settings.cannotChange'));
      let next: InstanceRow;
      const plugin = changes['plugin'];
      if (typeof plugin === 'string' && plugin !== row.plugin) {
        let found;
        try {
          found = (await client.getPlugin(plugin)).metadata;
        } catch (error) {
          return refused(presentPipelineError(error, i18n));
        }
        if (found === null) return refused(t('pipelines.settings.pluginUnavailable', { name: plugin }));
        const rest = Object.fromEntries(
          Object.entries(changes).filter(([key]) => key !== 'plugin' && key !== 'pipeline' && key !== 'satellite' && !key.startsWith('parameters.')),
        );
        const outcome = applyInstanceChanges(withNewPlugin(row, found, changes), [], rest);
        if (!outcome.ok) return refused(t(`pipelines.settings.problem.${outcome.reason}`));
        next = outcome.row;
      } else {
        const outcome = applyInstanceChanges(row, stages, changes);
        if (!outcome.ok) return refused(t(`pipelines.settings.problem.${outcome.reason}`));
        next = outcome.row;
      }
      const result = await saveItem({ [option]: rowsToJson(rows.map((candidate) => (candidate.name === row.name ? next : candidate))) });
      if (result.ok) {
        pipelines.reload();
        return result;
      }
      if (result.cancelled) return result;
      // The per-item save names the field by its key (`pipelines.instances`).
      const fieldKey = instancesField?.key ?? option;
      const placed = placeInstanceProblems(result.details[fieldKey] ?? result.details[option] ?? {}, row.name);
      const others = Object.entries(result.details)
        .filter(([key]) => key !== fieldKey && key !== option)
        .flatMap(([, inner]) => Object.values(inner));
      const message = [result.message, ...placed.rest, ...others].filter((part) => part !== null).join(' ');
      return {
        ...result,
        details: placed.details,
        message: message !== '' ? message : Object.keys(placed.details).length > 0 ? null : t('configuration.saveFailed'),
      };
    };

    const blocks: SectionBlock[] = [];
    if (row !== null) {
      for (const stage of unknownStages(input)) blocks.push({ kind: 'text', text: t('pipelines.settings.unknownStage', { stage }) });
      if (metadataRequest.status === 'error') blocks.push({ kind: 'text', text: t('pipelines.settings.pluginFailed', { name: row.plugin }) });
    } else {
      blocks.push({ kind: 'text', text: t('pipelines.settings.onlyParameters') });
    }
    if (shownGroups.length === 0) {
      blocks.push({ kind: 'text', text: t('pipelines.noParameters') });
      return blocks;
    }
    blocks.push({ kind: 'settings', groups: shownGroups, save });
    return blocks;
  };

  const itemOf = (name: string): CollectionItem => {
    const summary = list.find((instance) => instance.name === name) ?? null;
    const row = rows.find((candidate) => candidate.name === name) ?? null;
    const chosen = name === chosenName;
    const source = summary?.source ?? (row?.source?.kind === 'file' ? `file:sn:${row.source.id}` : (row?.source?.id ?? ''));
    const device = receiverOf(source, deviceList);
    const effective = chosen && applied?.name === name ? { ...summary, ...applied } : summary;
    const busy = pending !== null;
    const active = effective !== null && isActive(effective.state.name);

    const actions: ItemAction[] = [];
    if (effective !== null) {
      actions.push(
        { id: 'start', label: t('pipelines.start'), primary: true, quick: true, disabled: busy || active, onAct: () => void run(name, 'start') },
        { id: 'stop', label: t('pipelines.stop'), disabled: busy, onAct: () => void run(name, 'stop') },
        { id: 'restart', label: t('pipelines.restart'), disabled: busy, onAct: () => void run(name, 'restart') },
      );
    }
    if (row !== null && option !== null && mayChange) {
      actions.push(
        {
          id: 'duplicate',
          label: t('configuration.instances.duplicate'),
          disabled: busy || full || !choicesReady,
          onAct: () => {
            setAdding(duplicateRow(row, rows, nameMaxLength));
          },
        },
        {
          id: 'remove',
          label: t('sdr.configured.remove'),
          danger: true,
          disabled: busy,
          onAct: () => {
            askRemove(name, effective);
          },
        },
      );
    }

    const notReady = effective !== null && sourceNotReady(effective, device);
    const receiverLink = source === '' ? undefined : { label: t('pipelines.alert.openReceiver'), to: collectionPath('sdr-manager', source) };
    let alert: ItemAlertDescription | undefined;
    if (failure?.name === name) {
      alert = { tone: 'error', title: failure.title, text: failure.message };
    } else if (effective?.lastError != null) {
      alert = {
        tone: 'attention',
        title: t('pipelines.lastErrorTitle'),
        text: `${lastErrorSummary(effective.lastError, i18n)} ${t('pipelines.lastErrorAt', { time: timeText(effective.lastError.time, i18n) })}`,
        link: notReady ? receiverLink : undefined,
      };
    } else if (notReady) {
      alert = {
        tone: 'attention',
        title: t('pipelines.alert.notReadyTitle'),
        text: t('pipelines.alert.notReadyText', { state: receiverStateText(device, i18n) }),
        link: receiverLink,
      };
    } else if (effective?.restartNeeded === true) {
      alert = { tone: 'attention', title: t('pipelines.restartNeeded'), text: t('pipelines.restartNeededText') };
    }

    const pluginText = summary?.plugin ?? row?.plugin ?? '—';
    const pipelineText = summary?.pipeline ?? row?.pipeline ?? '—';
    const satellite = summary?.satellite ?? (row === null || row.satellite === '' ? null : row.satellite);
    const start = startText(row, summary, i18n);

    let stagesBlocks: SectionBlock[];
    let historyBlocks: SectionBlock[];
    if (!chosen) {
      stagesBlocks = [];
      historyBlocks = [];
    } else if (summary === null) {
      stagesBlocks = [{ kind: 'text', text: t('pipelines.notAppliedText') }];
      historyBlocks = [{ kind: 'text', text: t('pipelines.notAppliedText') }];
    } else if (detail === null) {
      const text = detailRequest.status === 'error' ? presentPipelineError(detailRequest.error, i18n) : t('pipelines.loadingDetail');
      stagesBlocks = [{ kind: 'text', text }];
      historyBlocks = [{ kind: 'text', text }];
    } else {
      stagesBlocks = [stagesBlock(detail.stages, i18n)];
      historyBlocks = [historyBlock(detail, i18n)];
    }

    return {
      id: name,
      name,
      description: t('pipelines.chain', { plugin: pluginText, pipeline: pipelineText }),
      state: effective === null ? { name: 'Stopped', reason: t('pipelines.notApplied') } : stateOf(effective.state, i18n),
      tag: start,
      summary: {
        receiver: source === '' ? '—' : source,
        satellite: satellite === null ? t('pipelines.noSatellite') : (satelliteName(satellite) ?? satellite),
        start,
      },
      actions,
      alert,
      sections: [
        {
          id: 'overview',
          label: t('pipelines.section.overview'),
          blocks: overviewBlocks({ name, summary: effective, row, device, satelliteName: satelliteName(satellite) }, i18n),
        },
        { id: 'settings', label: t('pipelines.section.settings'), blocks: chosen ? settingsBlocks(name, effective, row) : [] },
        { id: 'stages', label: t('pipelines.stages'), blocks: stagesBlocks },
        { id: 'history', label: t('pipelines.history'), blocks: historyBlocks },
      ],
    };
  };

  // A list the settings and the reception dialog choose from that could not be read: its error, never an empty choice.
  const failedList = [plugins, devices, satellites].find((request) => request.status === 'error');
  const toolbar = (
    <>
      {connection.status !== 'connected' && <p className="pipeline-muted">{t('pipelines.liveOff')}</p>}
      {failedList?.status === 'error' && <ErrorBlock error={failedList.error} onRetry={failedList.reload} />}
      {full && <p className="pipeline-muted">{t('configuration.instances.full', { maximum: formatNumber(instancesField.maxItems ?? 0) })}</p>}
    </>
  );

  const description: ScreenDescription = {
    module: MODULE,
    title: t('modules.pipelineManager'),
    purpose: t('pipelines.intro'),
    noun: { one: t('pipelines.noun.one'), many: t('pipelines.noun.many') },
    add:
      option !== null && mayChange && !full && failedList === undefined
        ? {
            label: t('pipelines.newReception'),
            onAdd: () => {
              if (choicesReady) setAdding(emptyRow());
              else setWantNew(true);
            },
          }
        : undefined,
    summaryColumns: [
      { id: 'receiver', label: t('pipelines.settings.receiver') },
      { id: 'satellite', label: t('pipelines.satellite') },
      { id: 'start', label: t('pipelines.settings.start') },
    ],
    items: names.map(itemOf),
    empty: { title: t('pipelines.emptyTitle'), text: t('pipelines.emptyText') },
    toolbar,
  };

  return (
    <>
      <CollectionScreen description={description} />
      {saveDialog}
      {adding !== null && option !== null && devices.data !== null && satellites.data !== null && (
        <ReceptionDialog
          initial={[...rows, adding]}
          index={rows.length}
          limits={{ nameMaxLength }}
          choices={{ plugins: plugins.data?.plugins ?? [], devices: devices.data, satellites: satellites.data, playbackNames }}
          api={client}
          option={option}
          saveItem={saveItem}
          onClose={(saved) => {
            setAdding(null);
            if (saved !== null) {
              pipelines.reload();
              void navigate(collectionPath(MODULE, saved));
            }
          }}
        />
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
          if (name !== null) void remove(name);
        }}
      />
    </>
  );
}
