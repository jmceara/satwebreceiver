// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { SdrDevice } from '../../api/types';
import { useCan } from '../../app/permissions';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { addressOf, protocolName } from '../sdr/remote';
import { DeviceFacts, SdrDeviceList, deviceTitle } from '../sdr/SdrDeviceList';
import { useSdrDevices, type SdrDeviceServices } from '../sdr/useSdrDevices';
import { ItemDialog } from './ItemDialog';
import type { SaveItem } from './itemSave';
import {
  RemoteConnectionFields,
  RemoteTestResult,
  useRemoteTests,
  useRowReasonText,
  type RemoteSourcesApi,
} from './RemoteSourcesEditor';
import { emptyRow, estimateBitsPerSecond, rowProblem, rowsToJson, type RemoteSourceRow } from './remoteSources';
import type { ApiClient } from '../../api/client';
import { receiverNeeds } from './receiverAdvice';
import { SdrDeviceForm } from './SdrDeviceForm';
import { usePluginMetadata } from './SimpleReceptionSetup';
import { problemFor, useCapabilities } from './SdrDevicesEditor';
import { entryFromJson, entryIsComplete, entryToJson, type EntriesJson, type EntryDraft } from './sdrEntry';

/** The device identifier the station gives a remote source (ADR-034 decision 3). */
export function remoteDeviceId(row: Pick<RemoteSourceRow, 'protocol' | 'id'>): string {
  return `${row.protocol}:net:${row.id.trim()}`;
}

interface ReceiversEditorProps {
  /** `sdr.devices` as stored. */
  readonly entries: EntriesJson;
  /** `sdr.remoteSources` as stored. */
  readonly remotes: readonly RemoteSourceRow[];
  /** The local receivers and the receiver settings are shown (the Advanced mode); otherwise only the remote connections. */
  readonly showLocal: boolean;
  /** The option names of the two lists in the section, `null` when the server does not describe one. */
  readonly devicesOption: string | null;
  readonly remoteOption: string | null;
  readonly remoteMax: number | null;
  readonly services: ReceiverServices;
  readonly saveItem: SaveItem;
  /** `pipelines.instances` as stored: the receptions that use a receiver decide what it needs (task 296). */
  readonly instances: unknown;
}

export type ReceiverServices = SdrDeviceServices & {
  readonly api: SdrDeviceServices['api'] & RemoteSourcesApi & Pick<ApiClient, 'getPlugins' | 'getPlugin'>;
};

/** What the open dialog edits: a device by identifier (with its remote source, if any), or a new remote source. */
type Editing = { readonly kind: 'device'; readonly id: string } | { readonly kind: 'newRemote' };

/**
 * Configuration → SDR (task 295, ADR-035): one list of the receivers of every driver, local and
 * remote, each with its state; *Configure* or *Edit* opens one dialog for the receiver (the
 * connection of a remote one and its receiver settings), *Remove* asks first, and every change is
 * saved from its dialog. The list follows the device channel; no editor opens inside the page.
 */
export function ReceiversEditor({ entries, remotes, showLocal, devicesOption, remoteOption, remoteMax, services, saveItem, instances }: ReceiversEditorProps) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const devices = useSdrDevices(services);
  const mayTest = useCan('config.change');
  const remoteTests = useRemoteTests(services.api);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);

  const list = devices.status === 'ready' ? devices.list : null;
  const remoteOf = (id: string) => remotes.findIndex((row) => remoteDeviceId(row) === id);
  const listed = (list?.devices ?? []).filter(
    (device) => device.driver !== 'file' && (showLocal ? device.detected || device.remote != null || Object.hasOwn(entries, device.id) : device.remote != null),
  );
  const listedIds = new Set(listed.map((device) => device.id));
  // Entries and sources the list does not have (a receiver that is not plugged in, a source not listed yet).
  const unlisted = [
    ...(showLocal ? Object.keys(entries) : []),
    ...remotes.map(remoteDeviceId),
  ].filter((id, index, all) => !listedIds.has(id) && all.indexOf(id) === index);
  const byId = new Map((list?.devices ?? []).map((device) => [device.id, device]));
  const configured = (id: string) => Object.hasOwn(entries, id) || remoteOf(id) >= 0;
  const nameOf = (id: string) => {
    const device = byId.get(id);
    if (device !== undefined) return deviceTitle(device, t('sdr.card.unknownModel'));
    const row = remotes[remoteOf(id)];
    return row === undefined ? id : row.name;
  };
  const full = remoteMax !== null && remotes.length >= remoteMax;

  const remove = async (id: string) => {
    const changes: Record<string, unknown> = {};
    if (devicesOption !== null && Object.hasOwn(entries, id)) {
      changes[devicesOption] = Object.fromEntries(Object.entries(entries).filter(([key]) => key !== id));
    }
    const index = remoteOf(id);
    if (remoteOption !== null && index >= 0) changes[remoteOption] = rowsToJson(remotes.filter((_, at) => at !== index));
    const result = await saveItem(changes);
    if (!result.ok && !result.cancelled) setRemoveError(result.message ?? t('configuration.parse.rowProblems'));
  };

  const actions = (id: string) => {
    const index = remoteOf(id);
    const row = remotes[index];
    const test = row === undefined ? undefined : remoteTests.tests[row.id];
    return (
      <>
        {(showLocal || index >= 0) && (
          <Button
            variant={configured(id) ? 'secondary' : 'primary'}
            onClick={() => {
              setEditing({ kind: 'device', id });
            }}
          >
            {configured(id) ? t('sdr.card.edit') : t('sdr.card.configure')}
          </Button>
        )}
        {row !== undefined && mayTest && (
          <Button
            aria-label={t('configuration.remote.testSource', { name: row.name })}
            disabled={test?.kind === 'running'}
            onClick={() => {
              remoteTests.run(row.id);
            }}
          >
            {test?.kind === 'running' ? t('configuration.remote.testing') : t('configuration.remote.test')}
          </Button>
        )}
        {configured(id) && (showLocal || index >= 0) && (
          <Button
            variant="danger"
            onClick={() => {
              setRemoveError(null);
              setRemoving(id);
            }}
          >
            {t('sdr.configured.remove')}
          </Button>
        )}
      </>
    );
  };
  const below = (id: string) => {
    const row = remotes[remoteOf(id)];
    return row === undefined ? null : <RemoteTestResult test={remoteTests.tests[row.id]} />;
  };

  const lastScan =
    list?.lastScan === null || list === null
      ? null
      : (() => {
          const date = new Date(list.lastScan);
          return Number.isNaN(date.getTime()) ? list.lastScan : formatDateTime(date, 'utc');
        })();

  const editingRemote = editing?.kind === 'device' ? remoteOf(editing.id) : -1;

  return (
    <div className="sdr-devices">
      <p className="field-help">{t('configuration.receivers.intro')}</p>
      {devices.status === 'loading' && <LoadingIndicator />}
      {devices.status === 'error' && <ErrorBlock error={devices.error} onRetry={devices.reload} />}
      {!showLocal && remotes.length === 0 && devices.status !== 'loading' && (
        <p className="sdr-unavailable">{t('configuration.remote.empty')}</p>
      )}
      {/* The configured receivers are listed even when the device list cannot be read. */}
      {devices.status !== 'loading' && (showLocal ? devices.status === 'ready' || unlisted.length > 0 : remotes.length > 0) && (
        <SdrDeviceList
          title={t('configuration.receivers.title')}
          devices={listed}
          refreshing={devices.status === 'ready' && devices.refreshing}
          outcome={devices.status === 'ready' ? devices.outcome : null}
          onRefresh={devices.status === 'ready' ? devices.refresh : devices.reload}
          lastScan={lastScan}
          actions={(device) => actions(device.id)}
          below={(device) => below(device.id)}
          hasExtra={unlisted.length > 0}
          extraCards={unlisted.map((id) => {
            const row = remotes[remoteOf(id)];
            return (
              <li key={id} className="sdr-card" data-device={id}>
                <div className="sdr-card-head">
                  <span className="sdr-card-name">{nameOf(id)}</span>
                  {row !== undefined && (
                    <Badge tone="info" dot={false}>
                      {t('configuration.receivers.remoteBadge', { protocol: protocolName(row.protocol) })}
                    </Badge>
                  )}
                </div>
                <p className="sdr-facts">
                  <code>{row === undefined ? id : addressOf(row.host, Number(row.port) || 0)}</code>
                </p>
                <Badge dot={false}>{t('sdr.state.disconnected')}</Badge>
                <div className="sdr-card-actions">{actions(id)}</div>
                {below(id)}
              </li>
            );
          })}
        />
      )}
      {remoteOption !== null && (
        <div className="structured-actions">
          <Button
            disabled={full}
            onClick={() => {
              setEditing({ kind: 'newRemote' });
            }}
          >
            {t('configuration.receivers.addRemote')}
          </Button>
          {full && <span className="field-help">{t('configuration.remote.full', { maximum: formatNumber(remoteMax) })}</span>}
        </div>
      )}
      {removeError !== null && (
        <p role="alert" className="field-error">
          {removeError}
        </p>
      )}

      {editing !== null && (
        <ReceiverDialog
          key={editing.kind === 'device' ? editing.id : 'new'}
          deviceId={editing.kind === 'device' ? editing.id : null}
          device={editing.kind === 'device' ? (byId.get(editing.id) ?? null) : null}
          name={editing.kind === 'device' ? nameOf(editing.id) : ''}
          entries={entries}
          remotes={remotes}
          remoteIndex={editing.kind === 'newRemote' ? null : editingRemote}
          showLocal={showLocal}
          devicesOption={devicesOption}
          remoteOption={remoteOption}
          services={services}
          saveItem={saveItem}
          instances={instances}
          onClose={() => {
            setEditing(null);
          }}
        />
      )}

      <ConfirmDialog
        open={removing !== null}
        title={t('configuration.receivers.removeTitle')}
        message={t('configuration.receivers.removeText', { name: removing === null ? '' : nameOf(removing) })}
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
    </div>
  );
}

interface ReceiverDialogProps {
  /** The device being edited; `null` for a new remote source. */
  readonly deviceId: string | null;
  readonly device: SdrDevice | null;
  readonly name: string;
  readonly entries: EntriesJson;
  readonly remotes: readonly RemoteSourceRow[];
  /** The remote source of the device (`-1`: none), or `null` for a new one. */
  readonly remoteIndex: number | null;
  readonly showLocal: boolean;
  readonly devicesOption: string | null;
  readonly remoteOption: string | null;
  readonly services: ReceiverServices;
  readonly saveItem: SaveItem;
  readonly instances: unknown;
  readonly onClose: () => void;
}

/**
 * The one dialog of a receiver (ADR-035 decision 2): the connection of a remote one, then its
 * receiver settings (startup, reconnection, frequency, rate, format, gain, Bias-T), with the network
 * use estimated from the chosen rate and format. Cancel discards; Save stores this receiver only.
 */
export function ReceiverDialog({
  deviceId,
  device,
  name,
  entries,
  remotes,
  remoteIndex,
  showLocal,
  devicesOption,
  remoteOption,
  services,
  saveItem,
  instances,
  onClose,
}: ReceiverDialogProps) {
  const { t, formatNumber } = useI18n();
  const reasonText = useRowReasonText();
  const mayControl = useCan('sdr.control');
  const isNew = remoteIndex === null;
  const isRemote = isNew || remoteIndex >= 0;
  // The rows with the one being edited at `index` (a new one at the end).
  const [rows, setRows] = useState<readonly RemoteSourceRow[]>(() =>
    isNew ? [...remotes, emptyRow(remotes)] : remotes,
  );
  const index = isNew ? remotes.length : remoteIndex;
  const row = index >= 0 ? rows[index] : undefined;
  const savedRow = index >= 0 && !isNew ? remotes[index] : undefined;
  const hadEntry = deviceId !== null && Object.hasOwn(entries, deviceId);
  const [initial] = useState<EntryDraft>(() => entryFromJson(deviceId === null ? {} : entries[deviceId]));
  const [entry, setEntry] = useState<EntryDraft>(initial);
  const [checked, setChecked] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<{ readonly devices: Readonly<Record<string, string>>; readonly remote: Readonly<Record<string, string>> }>({
    devices: {},
    remote: {},
  });
  // The receiver settings belong to the driver of the saved source: a new source, or one whose
  // protocol changes, has them once it is saved and the station has read the receiver.
  const protocolChanged = savedRow !== undefined && row !== undefined && savedRow.protocol !== row.protocol;
  const showReceiver = showLocal && deviceId !== null && !protocolChanged;
  const canProbe = mayControl && device !== null && device.detected && device.availability.state === 'free';
  const capabilities = useCapabilities(services.api, deviceId ?? '', canProbe && showReceiver);
  // The requirements of the plugins of the receptions that use this receiver (task 296); a failure
  // to read them leaves the form without a recommendation, never with an invented one.
  const plugins = usePluginMetadata(services.api);
  const needs =
    deviceId === null
      ? null
      : plugins.status === 'success'
        ? receiverNeeds(instances, deviceId, plugins.data)
        : plugins.status === 'error'
          ? receiverNeeds(instances, deviceId, [])
          : null;

  const save = async () => {
    setChecked(true);
    setError(null);
    const changes: Record<string, unknown> = {};
    if (row !== undefined && remoteOption !== null) {
      const reason = rowProblem(row, rows, index);
      if (reason !== null) {
        setError(reasonText(reason));
        return;
      }
      changes[remoteOption] = rowsToJson(rows);
    }
    if (devicesOption !== null && deviceId !== null) {
      if (protocolChanged && hadEntry) {
        changes[devicesOption] = Object.fromEntries(Object.entries(entries).filter(([key]) => key !== deviceId));
      } else if (showReceiver && (hadEntry || !isRemote || JSON.stringify(entry) !== JSON.stringify(initial))) {
        if (!entryIsComplete(entry)) {
          setError(t('configuration.parse.incompleteDevice'));
          return;
        }
        changes[devicesOption] = { ...entries, [deviceId]: entryToJson(entry) };
      }
    }
    setSaving(true);
    const result = await saveItem(changes);
    setSaving(false);
    if (result.ok) {
      onClose();
      return;
    }
    if (result.cancelled) return;
    const prefix = `${String(index)}.`;
    const remote = Object.fromEntries(
      Object.entries((remoteOption === null ? undefined : result.details[`sdr.${remoteOption}`]) ?? {})
        .filter(([path]) => path.startsWith(prefix))
        .map(([path, message]) => [path.slice(prefix.length), message]),
    );
    const devices = (devicesOption === null ? undefined : result.details[`sdr.${devicesOption}`]) ?? {};
    setProblems({ devices, remote });
    setError(result.message ?? (Object.keys(remote).length > 0 || Object.keys(devices).length > 0 ? null : t('configuration.saveFailed')));
  };

  // The network use of a remote receiver, from the rate chosen in its settings (ADR-034 decision 8).
  const rate = entry.settings?.sampleRate ?? null;
  const estimate =
    row === undefined ? null : (
      <section className="remote-estimate" aria-labelledby="remote-estimate-title">
        <h3 id="remote-estimate-title" className="sdr-heading">
          {t('configuration.remote.estimateTitle')} <Badge tone="attention" dot={false}>{t('configuration.remote.estimateBadge')}</Badge>
        </h3>
        <p className="sdrm-note">{row.protocol === 'spyserver' ? t('configuration.remote.estimateSpyserver') : t('configuration.remote.estimateRtltcp')}</p>
        <p role="status" className="remote-estimate-result">
          {rate === null
            ? t('configuration.receivers.estimateNeedsRate')
            : t('configuration.remote.estimateResult', {
                mbit: formatNumber(estimateBitsPerSecond(row.protocol, rate, 1, row.format) / 1e6, { maximumFractionDigits: 1 }),
                mbyte: formatNumber(estimateBitsPerSecond(row.protocol, rate, 1, row.format) / 8e6, { maximumFractionDigits: 1 }),
              })}
        </p>
        <p className="field-help">{t('sdr.advice.network')}</p>
      </section>
    );

  const title = isNew
    ? t('configuration.receivers.newRemoteTitle')
    : t('sdr.form.title', { name: row === undefined ? name : row.name.trim() === '' ? name : row.name.trim() });

  return (
    <ItemDialog open title={title} onCancel={onClose} onSave={() => void save()} saving={saving} error={error}>
      {device !== null && <DeviceFacts device={device} />}
      {row !== undefined && (
        <fieldset className="sdr-group">
          <legend>{t('configuration.receivers.connection')}</legend>
          <RemoteConnectionFields
            index={index}
            rows={rows}
            problems={problems.remote}
            checked={checked}
            rate={entry.settings?.sampleRate ?? null}
            onChange={(next) => {
              setRows(rows.map((current, at) => (at === index ? next : current)));
            }}
          />
        </fieldset>
      )}
      {isRemote && showLocal && !showReceiver && (
        <p className="field-help">{protocolChanged ? t('configuration.receivers.protocolChanged') : t('configuration.receivers.saveFirst')}</p>
      )}
      {showReceiver && (
        <SdrDeviceForm
          entry={entry}
          onChange={setEntry}
          capabilities={capabilities.view}
          onProbe={capabilities.probe}
          probing={capabilities.probing}
          onRetry={capabilities.reload}
          problem={(path) => problemFor(problems.devices, deviceId, path)}
          formatNote={row === undefined ? undefined : t('configuration.receivers.formatFromConnection')}
          needs={needs}
          receiverFooter={estimate}
        />
      )}
    </ItemDialog>
  );
}
