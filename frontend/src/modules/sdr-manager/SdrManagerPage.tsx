// SPDX-License-Identifier: GPL-3.0-or-later

import { RefreshCw } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useNavigate, useParams } from 'react-router';

import { api as applicationApi, socket as applicationSocket } from '../../api';
import { isApiClientError } from '../../api/errors';
import { isSdrStatusChanged } from '../../api/guards';
import { presentApiError } from '../../api/present';
import { SDR_STATUS_CHANNEL, type SdrDevice, type SdrDeviceStatus } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import {
  CollectionScreen,
  collectionPath,
  type CollectionItem,
  type ItemAction,
  type ItemAlertDescription,
  type ItemSection,
  type ScreenDescription,
  type SectionBlock,
} from '../../shared/collection';
import { editorOf, optionOf, valueAt } from '../configuration/fieldModel';
import { CANCELLED, refused, type SaveItem } from '../configuration/itemSave';
import { receiverNeeds } from '../configuration/receiverAdvice';
import { PlaybackDialog } from '../configuration/PlaybackFileDialog';
import { playbackMetadata, rowsFromJson as playbackFromJson, rowsToJson as playbackToJson } from '../configuration/playbackFiles';
import { ReceiverDialog, remoteDeviceId } from '../configuration/ReceiverDialog';
import { RemoteTestResult, useRemoteTests, useRowReasonText } from '../configuration/RemoteSourcesEditor';
import { estimateBitsPerSecond, rowsFromJson as remotesFromJson, rowsToJson, type RemoteSourceRow } from '../configuration/remoteSources';
import { entryFromJson, type EntriesJson } from '../configuration/sdrEntry';
import { usePluginMetadata } from '../configuration/SimpleReceptionSetup';
import { useItemSave } from '../configuration/useItemSave';
import { addressOf, protocolName, remoteStateOf } from '../sdr/remote';
import { RescanResult, deviceTitle, useDeviceReason } from '../sdr/SdrDeviceList';
import { useSdrDevices } from '../sdr/useSdrDevices';
import { useCommand } from '../spectrum/useCommand';
import { useConnectionHistory } from './connectionHistory';
import { ControlsCard } from './ControlsCard';
import { capabilityBlocks, historyBlock, isOpen, overviewBlocks, receiverState, unlistedOverview } from './receiverSections';
import {
  applyPlaybackChanges,
  instancesUsingFile,
  placePlaybackProblems,
  playbackDeviceId,
  playbackSettingsGroups,
} from './playbackSettings';
import { applyReceiverChanges, biasTurnsOn, placeProblems, receiverSettingsGroups, type ReceiverSettingsInput } from './receiverSettings';
import type { SdrManagerServices } from './services';

export { isOpen };

const APPLICATION_SERVICES: SdrManagerServices = { api: applicationApi, socket: applicationSocket };

const SECTION_IDS = ['overview', 'settings', 'controls', 'capabilities', 'history'] as const;
type SectionId = (typeof SECTION_IDS)[number];

/** `pipelines.instances` of the document: the receptions that use each receiver (task 296). */
function instancesOf(settings: Record<string, unknown>): unknown {
  const pipelines = settings['pipelines'];
  return typeof pipelines === 'object' && pipelines !== null ? (pipelines as Record<string, unknown>)['instances'] : undefined;
}

/** A question the save waits on (the Bias-T, as the dialog asked it): `ask` resolves with the answer. */
function useAskFirst() {
  const pending = useRef<((go: boolean) => void) | null>(null);
  const [asking, setAsking] = useState(false);
  const ask = useCallback(
    () =>
      new Promise<boolean>((resolve) => {
        pending.current = resolve;
        setAsking(true);
      }),
    [],
  );
  const answer = useCallback((go: boolean) => {
    setAsking(false);
    const resolve = pending.current;
    pending.current = null;
    resolve?.(go);
  }, []);
  return { asking, ask, answer };
}

/**
 * The status of the chosen receiver: read when it changes and kept current by the `sdr.status`
 * channel; none for a receiver the list does not have.
 */
function useChosenStatus(services: SdrManagerServices, device: SdrDevice | null) {
  const id = device?.id ?? null;
  const lifecycle = device?.availability.lifecycle ?? null;
  const { api, socket } = services;
  const load = useCallback(
    async (signal: AbortSignal) => (id === null ? null : { id, value: await api.getSdrDeviceStatus(id, { signal }) }),
    // The life cycle comes from the device list; a change of it reads the status again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, id, lifecycle],
  );
  const request = useRequest(load);
  const [pushed, setPushed] = useState<{ readonly id: string; readonly lifecycle: string | null; readonly value: SdrDeviceStatus } | null>(null);
  useEffect(() => {
    if (id === null) return undefined;
    return socket.subscribe(SDR_STATUS_CHANNEL, isSdrStatusChanged, {
      onEvent: (event) => {
        const mine = event.data.devices.find((entry) => entry.device === id);
        if (mine !== undefined) setPushed({ id, lifecycle, value: mine });
      },
    });
  }, [socket, id, lifecycle]);
  const accept = useCallback(
    (value: SdrDeviceStatus) => {
      if (id !== null) setPushed({ id, lifecycle, value });
    },
    [id, lifecycle],
  );
  const own = pushed !== null && pushed.id === id && pushed.lifecycle === lifecycle ? pushed.value : null;
  const value = own ?? (request.data !== null && request.data.id === id ? request.data.value : null);
  return { value, error: request.status === 'error' ? request.error : null, reload: request.reload, accept };
}

/**
 * The SDR Manager as the Receivers collection screen (task 327, ADR-038): every receiver the station
 * can use — detected on this computer, remote sources, and configured receivers that are not
 * detected — with its state; the chosen one (`/sdr-manager/<receiver>/<section>`) shows its
 * Overview, its Settings (the receiver dialog of Configuration → SDR in groups, saved here; a raw IQ file
 * declared in `sdr.playbackFiles` is an item too, task 328),
 * its live Controls once it is open, its Capabilities and the connection History seen meanwhile.
 * The screen holds no device logic: it renders what the station reports and forwards commands.
 */
export function SdrManagerPage({ services = APPLICATION_SERVICES }: { readonly services?: SdrManagerServices }) {
  const i18n = useI18n();
  const { t, formatDateTime, formatNumber } = i18n;
  const params = useParams<{ item?: string }>();
  const navigate = useNavigate();
  const { api } = services;
  const devices = useSdrDevices(services);
  const canControl = useCan('sdr.control');
  const mayViewConfig = useCan('config.view');
  const mayChange = useCan('config.change');
  const deviceReason = useDeviceReason();
  const rowReasonText = useRowReasonText();
  const remoteTests = useRemoteTests(api);

  // The configuration the settings are kept in, read only by an account that may see it.
  const loadSchema = useCallback(
    (signal: AbortSignal) => (mayViewConfig ? api.getConfigSchema({ signal }) : Promise.resolve(null)),
    [api, mayViewConfig],
  );
  const loadConfig = useCallback(
    (signal: AbortSignal) => (mayViewConfig ? api.getConfig({ signal }) : Promise.resolve(null)),
    [api, mayViewConfig],
  );
  const schema = useRequest(loadSchema);
  const config = useRequest(loadConfig);
  const sdrFields = (schema.data?.fields ?? []).filter((field) => field.key.startsWith('sdr.'));
  const devicesField = sdrFields.find((field) => editorOf(field) === 'sdrDevices');
  const remoteField = sdrFields.find((field) => editorOf(field) === 'remoteSources');
  const playbackField = sdrFields.find((field) => editorOf(field) === 'playbackFiles');
  const playbackMeta = playbackField === undefined ? null : playbackMetadata(playbackField);
  const settings = config.data?.settings ?? {};
  const files = playbackField === undefined ? [] : playbackFromJson(valueAt(settings, playbackField));
  const entries: EntriesJson = devicesField === undefined ? {} : ((valueAt(settings, devicesField) as EntriesJson | undefined) ?? {});
  const remotes: readonly RemoteSourceRow[] = remoteField === undefined ? [] : remotesFromJson(valueAt(settings, remoteField));
  const options = {
    devices: devicesField === undefined ? null : optionOf(devicesField),
    remotes: remoteField === undefined ? null : optionOf(remoteField),
    files: playbackField === undefined ? null : optionOf(playbackField),
  };
  const remoteMax = remoteField?.maxItems ?? null;
  const configReady = config.data !== null && schema.data !== null;
  const { saveItem, dialog: saveDialog } = useItemSave({
    api,
    section: 'sdr',
    fields: sdrFields,
    settings,
    revision: config.data?.revision ?? '',
    onSaved: () => {
      config.reload();
    },
    onConflict: () => {
      config.reload();
    },
  });
  const plugins = usePluginMetadata(api);

  const list = devices.status === 'ready' ? devices.list : null;
  const history = useConnectionHistory(list);
  const listedDevices = list?.devices ?? [];
  const listedIds = new Set(listedDevices.map((device) => device.id));
  const remoteIndexOf = (id: string) => remotes.findIndex((row) => remoteDeviceId(row) === id);
  const fileIndexOf = (id: string) => files.findIndex((file) => playbackDeviceId(file.name) === id);
  // Configured receivers the list does not have (not plugged in, or a source not listed yet).
  const unlisted = [...Object.keys(entries), ...remotes.map(remoteDeviceId), ...files.map((file) => playbackDeviceId(file.name))].filter(
    (id, index, all) => !listedIds.has(id) && all.indexOf(id) === index,
  );
  const itemIds = [...listedDevices.map((device) => device.id), ...unlisted];
  const chosenId = params.item ?? itemIds[0] ?? null;
  const chosenDevice = listedDevices.find((device) => device.id === chosenId) ?? null;
  const chosenKnown = chosenId !== null && itemIds.includes(chosenId);

  // The detail of the chosen receiver: its capabilities (read again when it opens or closes) and status.
  const chosenLifecycle = chosenDevice?.availability.lifecycle ?? null;
  // Kept with the receiver it was asked for, so a reload for another one never shows the old answer.
  const loadCapabilities = useCallback(
    async (signal: AbortSignal) =>
      chosenId === null || !chosenKnown ? null : { id: chosenId, answer: await api.getSdrCapabilities(chosenId, { signal }) },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, chosenId, chosenKnown, chosenLifecycle],
  );
  const capabilities = useRequest(loadCapabilities);
  const capsAnswer = capabilities.data !== null && capabilities.data.id === chosenId ? capabilities.data.answer : null;
  const caps = capsAnswer?.capabilities ?? null;
  const status = useChosenStatus(services, chosenDevice);
  const probe = useCommand(() => api.probeSdrDevice(chosenId ?? ''));
  const connect = useCommand(() => api.connectSdrDevice(chosenId ?? ''));
  const disconnect = useCommand(() => api.disconnectSdrDevice(chosenId ?? ''));
  // A command's failure belongs to the receiver it was sent to.
  const [commandFor, setCommandFor] = useState<string | null>(null);

  const [adding, setAdding] = useState(false);
  const [addingFile, setAddingFile] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const bias = useAskFirst();

  const header = <PageHeader title={t('modules.sdrManager')} subtitle={t('sdrManager.intro')} />;
  if (devices.status !== 'ready' || list === null) {
    return (
      <>
        {header}
        {devices.status === 'error' ? <ErrorBlock error={devices.error} onRetry={devices.reload} /> : <LoadingIndicator />}
      </>
    );
  }

  const lastScan =
    list.lastScan === null
      ? null
      : (() => {
          const date = new Date(list.lastScan);
          return Number.isNaN(date.getTime()) ? list.lastScan : formatDateTime(date, 'utc');
        })();
  const nameOf = (id: string) => {
    const device = listedDevices.find((entry) => entry.id === id);
    const file = files[fileIndexOf(id)];
    if (file !== undefined) return file.name;
    if (device !== undefined) return deviceTitle(device, t('sdr.card.unknownModel'));
    const row = remotes[remoteIndexOf(id)];
    return row === undefined ? (files[fileIndexOf(id)]?.name ?? id) : row.name;
  };
  const configured = (id: string) => Object.hasOwn(entries, id) || remoteIndexOf(id) >= 0 || fileIndexOf(id) >= 0;
  const texts = { t, formatNumber };

  const remove = async (id: string) => {
    const changes: Record<string, unknown> = {};
    if (options.devices !== null && Object.hasOwn(entries, id)) {
      changes[options.devices] = Object.fromEntries(Object.entries(entries).filter(([key]) => key !== id));
    }
    const index = remoteIndexOf(id);
    if (options.remotes !== null && index >= 0) changes[options.remotes] = rowsToJson(remotes.filter((_, at) => at !== index));
    const fileIndex = fileIndexOf(id);
    if (options.files !== null && fileIndex >= 0) changes[options.files] = playbackToJson(files.filter((_, at) => at !== fileIndex));
    const result = await saveItem(changes);
    if (result.ok) {
      void navigate(collectionPath('sdr-manager'));
      return;
    }
    if (!result.cancelled) setRemoveError(result.message ?? t('configuration.parse.rowProblems'));
  };

  /** The save of the Settings of a raw IQ file: its fields back into its entry of `sdr.playbackFiles`. */
  const saveFile =
    (index: number, option: string): SaveItem =>
    async (changes) => {
      if (!mayChange) return refused(t('receivers.settings.cannotChange'));
      const applied = applyPlaybackChanges({ rows: files, index }, option, changes);
      if (!applied.ok) return refused(t(`configuration.parse.${applied.reason}`));
      const result = await saveItem(applied.changes);
      if (result.ok || result.cancelled) return result;
      const placed = placePlaybackProblems(result.details, files[index]?.name ?? '', option);
      const message = [result.message, ...placed.rest].filter((part) => part !== null).join(' ');
      return {
        ...result,
        details: placed.details,
        message: message !== '' ? message : Object.keys(placed.details).length > 0 ? null : t('configuration.saveFailed'),
      };
    };

  /** The Settings section of the chosen receiver. */
  const settingsBlocks = (id: string, device: SdrDevice | null): SectionBlock[] => {
    if (!mayViewConfig) return [{ kind: 'text', text: t('receivers.settings.cannotView') }];
    if (!configReady) {
      return [{ kind: 'text', text: config.status === 'error' || schema.status === 'error' ? t('receivers.settings.failed') : t('receivers.settings.loading') }];
    }
    const fileIndex = fileIndexOf(id);
    if (fileIndex >= 0 && playbackMeta !== null && options.files !== null) {
      return [{ kind: 'settings', groups: playbackSettingsGroups({ rows: files, index: fileIndex, metadata: playbackMeta }, texts), save: saveFile(fileIndex, options.files) }];
    }
    if (device?.driver === 'file' || fileIndex >= 0) return [{ kind: 'text', text: t('receivers.settings.file') }];
    const remoteIndex = remoteIndexOf(id);
    const input: ReceiverSettingsInput = {
      deviceId: id,
      entries,
      remotes,
      remoteIndex,
      capabilities: caps,
      needs:
        plugins.status === 'success'
          ? receiverNeeds(instancesOf(settings), id, plugins.data)
          : plugins.status === 'error'
            ? receiverNeeds(instancesOf(settings), id, [])
            : null,
    };
    const groups = receiverSettingsGroups(input, texts);
    const fieldOptions = groups.flatMap((group) => group.fields.map((field) => field.option));
    const save: SaveItem = async (changes) => {
      if (!mayChange) return refused(t('receivers.settings.cannotChange'));
      if (biasTurnsOn(changes) && !(await bias.ask())) return CANCELLED;
      const applied = applyReceiverChanges(input, options, changes);
      if (!applied.ok) {
        return refused(applied.reason === 'incompleteDevice' ? t('configuration.parse.incompleteDevice') : rowReasonText(applied.reason));
      }
      const result = await saveItem(applied.changes);
      if (result.ok || result.cancelled) return result;
      const placed = placeProblems(result.details, input, options, fieldOptions);
      const message = [result.message, ...placed.rest].filter((part) => part !== null).join(' ');
      return {
        ...result,
        details: placed.details,
        message: message !== '' ? message : Object.keys(placed.details).length > 0 ? null : t('configuration.saveFailed'),
      };
    };
    const blocks: SectionBlock[] = [];
    if (capabilities.status === 'loading' && capsAnswer === null) blocks.push({ kind: 'text', text: t('sdr.form.loadingCapabilities') });
    else if (capabilities.status === 'error') blocks.push({ kind: 'text', text: t('sdr.form.capabilitiesFailed') });
    else if (capsAnswer?.source === 'lastKnown') {
      const observed = capsAnswer.observedAt === null ? null : new Date(capsAnswer.observedAt);
      blocks.push({
        kind: 'text',
        text: t('sdr.form.lastKnown', { time: observed === null || Number.isNaN(observed.getTime()) ? '—' : formatDateTime(observed, 'utc') }),
      });
    } else if (caps === null) blocks.push({ kind: 'text', text: t('sdr.form.receiverNeedsCapabilities') });
    const row = remotes[remoteIndex];
    if (row !== undefined) {
      // As the dialog says it: the protocols have no password and no encryption.
      blocks.push({ kind: 'text', text: `${t('configuration.remote.noSecurityTitle')}. ${t('configuration.remote.noSecurity')}` });
      const rate = entryFromJson(entries[id]).settings?.sampleRate ?? null;
      const bits = rate === null ? null : estimateBitsPerSecond(row.protocol, rate, 1, row.format);
      blocks.push({
        kind: 'facts',
        heading: t('configuration.remote.estimateTitle'),
        rows: [
          {
            id: 'estimate',
            label: row.protocol === 'spyserver' ? t('configuration.remote.estimateSpyserver') : t('configuration.remote.estimateRtltcp'),
            value:
              bits === null
                ? t('receivers.settings.estimateNeedsRate')
                : t('configuration.remote.estimateResult', {
                    mbit: formatNumber(bits / 1e6, { maximumFractionDigits: 1 }),
                    mbyte: formatNumber(bits / 8e6, { maximumFractionDigits: 1 }),
                  }),
            note: `${t('configuration.remote.estimateBadge')} · ${t('sdr.advice.network')}`,
          },
        ],
      });
    }
    blocks.push({ kind: 'settings', groups, save });
    return blocks;
  };

  /** The live controls of the chosen receiver: offered once it is open and its capabilities are known. */
  const controlsBlocks = (device: SdrDevice): SectionBlock[] => {
    // A closed receiver says how to reach its controls first, whatever is known of its capabilities.
    if (!isOpen(device)) return [{ kind: 'text', text: t('sdrManager.controls.connectFirst') }];
    if (caps === null) return [{ kind: 'text', text: t('sdrManager.capabilities.unknown') }];
    if (status.value === null) {
      return [{ kind: 'live', content: status.error === null ? <LoadingIndicator /> : <ErrorBlock error={status.error} onRetry={status.reload} /> }];
    }
    return [
      {
        kind: 'live',
        summary: t('receivers.controls.summary'),
        content: (
          <ControlsCard services={services} device={device} status={status.value} capabilities={caps} onStatus={status.accept} />
        ),
      },
    ];
  };

  const actionsOf = (id: string, device: SdrDevice | null): ItemAction[] => {
    const actions: ItemAction[] = [];
    const busy = connect.pending || disconnect.pending;
    if (device !== null && canControl) {
      const open = isOpen(device);
      const lifecycle = device.availability.lifecycle;
      // A remote source that is reconnecting is owned: Disconnect cancels the reconnection.
      const held = open || lifecycle === 'reconnecting' || lifecycle === 'connecting';
      const owner = device.availability.owner;
      const remote = remoteStateOf(device);
      if (device.detected && !held) {
        actions.push({
          id: 'connect',
          primary: true,
          label: connect.pending
            ? t('sdrManager.actions.connecting')
            : remote === 'waiting' || remote === 'failed'
              ? t('receivers.actions.reconnectNow')
              : t('sdrManager.actions.connect'),
          disabled: busy || owner !== null,
          onAct: () => {
            setCommandFor(id);
            void connect.run().then(() => {
              devices.reload();
            });
          },
        });
      }
      if (held) {
        actions.push({
          id: 'disconnect',
          label: disconnect.pending ? t('sdrManager.actions.disconnecting') : t('sdrManager.actions.disconnect'),
          disabled: busy || owner !== null,
          onAct: () => {
            setCommandFor(id);
            void disconnect.run().then((answer) => {
              if (answer !== null) devices.reload();
            });
          },
        });
      }
      if (capsAnswer?.source === 'unknown' && device.detected && owner === null && !open) {
        actions.push({
          id: 'probe',
          label: probe.pending ? t('sdr.form.probing') : t('sdr.form.probe'),
          disabled: probe.pending,
          onAct: () => {
            setCommandFor(id);
            void probe.run().then((answer) => {
              if (answer !== null) capabilities.reload();
            });
          },
        });
      }
    }
    if (device === null && canControl) {
      actions.push({ id: 'search', label: devices.refreshing ? t('sdr.detected.refreshing') : t('receivers.actions.searchAgain'), disabled: devices.refreshing, onAct: devices.refresh });
    }
    const row = remotes[remoteIndexOf(id)];
    if (row !== undefined && mayChange) {
      const test = remoteTests.tests[row.id];
      actions.push({
        id: 'test',
        label: test?.kind === 'running' ? t('configuration.remote.testing') : t('configuration.remote.test'),
        disabled: test?.kind === 'running',
        onAct: () => {
          remoteTests.run(row.id);
        },
      });
    }
    if (mayChange && configured(id)) {
      actions.push({
        id: 'remove',
        danger: true,
        label: t('sdr.configured.remove'),
        onAct: () => {
          setRemoveError(null);
          setRemoving(id);
        },
      });
    }
    return actions;
  };

  const alertOf = (id: string, device: SdrDevice | null): ItemAlertDescription | undefined => {
    const failure = connect.error ?? disconnect.error ?? probe.error;
    // A Connect to a remote source that does not answer is not a refusal: the source is now reconnecting.
    if (commandFor === id && failure !== null && !(isApiClientError(failure) && failure.code === 'device.reconnecting')) {
      return { tone: 'error', title: t('sdrManager.actions.refusedTitle'), text: presentApiError(failure, i18n).message };
    }
    if (removing === null && removeError !== null && configured(id)) {
      return { tone: 'error', title: t('receivers.removeFailed'), text: removeError };
    }
    if (device !== null && device.availability.standardState === 'Error') {
      return { tone: 'error', title: t('receivers.alert.errorTitle'), text: deviceReason(device) ?? t('sdr.reason.unknown') };
    }
    if (device !== null && isOpen(device) && device.availability.owner !== null) {
      return { tone: 'info', title: t('receivers.alert.ownedTitle'), text: t('sdrManager.actions.ownedNote', { pipeline: device.availability.owner.pipeline }) };
    }
    return undefined;
  };

  const sectionLabel = (section: SectionId) => t(`receivers.section.${section}`);
  const itemOf = (id: string): CollectionItem => {
    const device = listedDevices.find((entry) => entry.id === id) ?? null;
    const row = remotes[remoteIndexOf(id)];
    const remote = device?.remote ?? null;
    const file = files[fileIndexOf(id)];
    const isFile = file !== undefined || device?.driver === 'file';
    const address =
      file !== undefined
        ? file.path
        : remote !== null
          ? addressOf(remote.host, remote.port)
          : row !== undefined
            ? addressOf(row.host, Number(row.port) || 0)
            : device === null
              ? id
              : (device.serial ?? t('sdr.card.noSerial'));
    const connection = isFile
      ? t('receivers.connection.file')
      : remote !== null
        ? protocolName(remote.protocol)
        : row !== undefined
          ? protocolName(row.protocol)
          : t('receivers.connection.local');
    const owner = device?.availability.owner ?? null;
    const users = file === undefined ? [] : instancesUsingFile(instancesOf(settings), file.name);
    const usedBy = owner !== null ? owner.pipeline : users.length > 0 ? users.join(', ') : '—';
    const base = {
      id,
      name: nameOf(id),
      description: `${connection} · ${address}`,
      state: receiverState(device, device === null ? null : deviceReason(device), texts),
      tag:
        device?.simulated === true
          ? t('sdr.card.simulated')
          : isFile
            ? connection
            : remote !== null || row !== undefined
            ? t('sdr.remote.badge', { protocol: connection })
            : configured(id)
              ? t('sdr.card.configured')
              : undefined,
      summary: { connection, address, usedBy },
    };
    const ids = SECTION_IDS.filter((section) => section !== 'controls' || (device !== null && canControl && device.driver !== 'file'));
    if (id !== chosenId) {
      return { ...base, sections: ids.map((section) => ({ id: section, label: sectionLabel(section), blocks: [] })) };
    }
    const test = row === undefined ? undefined : remoteTests.tests[row.id];
    const overview: SectionBlock[] =
      device === null
        ? unlistedOverview(id, row ?? null, lastScan, texts)
        : overviewBlocks({ device, status: status.value, lastScan }, texts);
    if (test !== undefined) overview.push({ kind: 'live', content: <RemoteTestResult test={test} /> });
    if (file !== undefined) {
      const frequencyMhz = file.frequencyHz === null ? '—' : formatNumber(file.frequencyHz / 1e6, { maximumFractionDigits: 6 });
      overview.push({
        kind: 'facts',
        heading: t('receivers.group.file'),
        rows: [
          { id: 'file-path', label: t('configuration.playback.path'), value: file.path === '' ? '—' : file.path, mono: true },
          { id: 'file-format', label: t('configuration.playback.format'), value: file.format === '' ? '—' : file.format, mono: true },
          { id: 'file-rate', label: t('configuration.playback.sampleRate'), value: file.sampleRate === null ? '—' : t('sdr.units.sps', { value: formatNumber(file.sampleRate) }) },
          { id: 'file-frequency', label: t('configuration.playback.frequency'), value: frequencyMhz, unit: file.frequencyHz === null ? undefined : 'MHz' },
          { id: 'file-used', label: t('sdrManager.status.owner'), value: usedBy },
        ],
      });
    }
    const sections: ItemSection[] = ids.map((section): ItemSection => {
      switch (section) {
        case 'overview':
          return { id: section, label: sectionLabel(section), blocks: overview };
        case 'settings':
          return { id: section, label: sectionLabel(section), blocks: settingsBlocks(id, device) };
        case 'controls':
          return { id: section, label: sectionLabel(section), blocks: device === null ? [] : controlsBlocks(device) };
        case 'capabilities':
          return {
            id: section,
            label: sectionLabel(section),
            blocks:
              caps === null || capsAnswer === null
                ? [
                    {
                      kind: 'text',
                      text:
                        capabilities.status === 'error'
                          ? t('sdr.form.capabilitiesFailed')
                          : capabilities.status === 'loading'
                            ? t('sdr.form.loadingCapabilities')
                            : t('sdrManager.capabilities.unknown'),
                    },
                  ]
                : capabilityBlocks(caps, capsAnswer.source, texts),
          };
        case 'history':
          return {
            id: section,
            label: sectionLabel(section),
            blocks: [{ kind: 'text', text: t('receivers.history.note') }, historyBlock(history[id] ?? [], texts)],
          };
      }
    });
    return { ...base, actions: actionsOf(id, device), alert: alertOf(id, device), sections };
  };

  const full = remoteMax !== null && remotes.length >= remoteMax;
  const filesLimit = playbackMeta?.maxItems ?? null;
  const filesFull = filesLimit !== null && files.length >= filesLimit;
  const toolbar = (
    <>
      {canControl && (
        <Button variant="secondary" onClick={devices.refresh} disabled={devices.refreshing} aria-busy={devices.refreshing}>
          <span className={devices.refreshing ? 'sdr-spin' : undefined}>
            <Icon icon={RefreshCw} />
          </span>
          {devices.refreshing ? t('sdr.detected.refreshing') : t('sdr.detected.refresh')}
        </Button>
      )}
      <span className="sdr-last-scan">{lastScan === null ? t('sdr.detected.neverScanned') : t('sdr.detected.lastScan', { time: lastScan })}</span>
      {mayChange && configReady && playbackMeta !== null && (
        <Button
          variant="secondary"
          disabled={filesFull}
          onClick={() => {
            setAddingFile(true);
          }}
        >
          {t('receivers.addFile')}
        </Button>
      )}
      {full && <span className="field-help">{t('configuration.remote.full', { maximum: formatNumber(remoteMax) })}</span>}
      {filesLimit !== null && filesFull && <span className="field-help">{t('configuration.playback.full', { maximum: formatNumber(filesLimit) })}</span>}
      <RescanResult outcome={devices.outcome} />
    </>
  );

  const description: ScreenDescription = {
    module: 'sdr-manager',
    title: t('modules.sdrManager'),
    purpose: t('sdrManager.intro'),
    noun: { one: t('receivers.noun.one'), many: t('receivers.noun.many') },
    add:
      options.remotes !== null && mayChange && configReady && !full
        ? {
            label: t('configuration.receivers.addRemote'),
            onAdd: () => {
              setAdding(true);
            },
          }
        : undefined,
    summaryColumns: [
      { id: 'connection', label: t('receivers.fact.connection') },
      { id: 'address', label: t('receivers.summary.address') },
      { id: 'usedBy', label: t('sdrManager.status.owner') },
    ],
    items: itemIds.map(itemOf),
    empty: { title: t('sdr.detected.emptyTitle'), text: t('receivers.emptyText') },
    toolbar,
  };

  return (
    <>
      <CollectionScreen description={description} />
      {saveDialog}
      {adding && (
        <ReceiverDialog
          deviceId={null}
          device={null}
          name=""
          entries={entries}
          remotes={remotes}
          remoteIndex={null}
          showLocal
          devicesOption={options.devices}
          remoteOption={options.remotes}
          services={services}
          saveItem={saveItem}
          instances={instancesOf(settings)}
          onClose={() => {
            setAdding(false);
          }}
        />
      )}
      {addingFile && playbackMeta !== null && options.files !== null && (
        <PlaybackDialog
          index={null}
          rows={files}
          metadata={playbackMeta}
          option={options.files}
          saveItem={saveItem}
          onClose={() => {
            setAddingFile(false);
          }}
        />
      )}
      <ConfirmDialog
        open={removing !== null}
        title={removing !== null && fileIndexOf(removing) >= 0 ? t('configuration.playback.removeTitle') : t('configuration.receivers.removeTitle')}
        message={
          removing !== null && fileIndexOf(removing) >= 0
            ? t('configuration.playback.removeText', { name: nameOf(removing) })
            : t('configuration.receivers.removeText', { name: removing === null ? '' : nameOf(removing) })
        }
        confirmLabel={t('sdr.configured.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => {
          const id = removing;
          setRemoving(null);
          if (id !== null) void remove(id);
        }}
      />
      <ConfirmDialog
        open={bias.asking}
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
          bias.answer(false);
        }}
        onConfirm={() => {
          bias.answer(true);
        }}
      />
    </>
  );
}
