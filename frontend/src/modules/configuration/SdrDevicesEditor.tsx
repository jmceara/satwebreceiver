// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import type { SdrCapabilitiesAnswer, SdrDevice } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import {
  DeviceFacts,
  DeviceStateBadge,
  SdrDeviceList,
  deviceTitle,
} from '../sdr/SdrDeviceList';
import { useSdrDevices, type SdrDeviceServices } from '../sdr/useSdrDevices';
import { SdrDeviceForm, type CapabilitiesView } from './SdrDeviceForm';
import { entryFromJson, entryToJson, type EntriesJson, type EntryDraft } from './sdrEntry';

interface SdrDevicesEditorProps {
  /** The entries of `sdr.devices` as the draft of the field holds them. */
  readonly value: EntriesJson;
  readonly onChange: (entries: EntriesJson) => void;
  readonly services: SdrDeviceServices;
  /** The problems the server reported, by their path inside the field (`<device id>.settings.gain`). */
  readonly problems: Readonly<Record<string, string>>;
}

/** The first problem of the server at or under `path` of the entry `id`; `''` is the entry itself. */
function problemFor(problems: Readonly<Record<string, string>>, id: string, path: string): string | undefined {
  const base = path === '' ? id : `${id}.${path}`;
  for (const [key, message] of Object.entries(problems)) {
    if (key === base) return message;
    if (path !== '' && (key.startsWith(`${base}.`) || key.startsWith(`${base}[`))) return message;
  }
  return undefined;
}

/** Whether the server reported any problem inside the entry. */
function hasProblem(problems: Readonly<Record<string, string>>, id: string): boolean {
  return Object.keys(problems).some((key) => key === id || key.startsWith(`${id}.`));
}

/**
 * The capabilities of the device being edited: read from the server, read from the device by a
 * probe when they are not known and the device is free (once, on its own, and again on request),
 * and shown as what they are: live, last known or unknown.
 */
export function useCapabilities(
  api: SdrDeviceServices['api'],
  id: string,
  canProbe: boolean,
): { view: CapabilitiesView; probe: (() => void) | null; probing: boolean; reload: () => void } {
  const load = useCallback((signal: AbortSignal) => api.getSdrCapabilities(id, { signal }), [api, id]);
  const request = useRequest(load);
  const [probed, setProbed] = useState<{ readonly id: string; readonly answer: SdrCapabilitiesAnswer } | null>(null);
  const [probing, setProbing] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const attempted = useRef<string | null>(null);

  const probe = useCallback(() => {
    setProbing(true);
    setFailure(null);
    api.probeSdrDevice(id).then(
      (answer) => {
        setProbing(false);
        setProbed({ id, answer });
      },
      (error: unknown) => {
        setProbing(false);
        setFailure(error);
      },
    );
  }, [api, id]);

  const unknown = request.status === 'success' && request.data.source === 'unknown';
  useEffect(() => {
    if (unknown && canProbe && attempted.current !== id) {
      attempted.current = id;
      probe();
    }
  }, [unknown, canProbe, id, probe]);

  const answer = probed?.id === id ? probed.answer : request.data;
  let view: CapabilitiesView;
  if (answer !== null && answer.source !== 'unknown') view = { status: 'ready', answer };
  else if (failure !== null) view = { status: 'error', error: failure };
  else if (request.status === 'error') view = { status: 'error', error: request.error };
  else if (answer === null) view = { status: 'loading' };
  else view = { status: 'ready', answer };
  const reload = () => {
    setFailure(null);
    setProbed(null);
    attempted.current = null;
    request.reload();
  };
  return { view, probe: canProbe ? probe : null, probing, reload };
}

/** One entry of the device being edited: its title, its form and the button that closes it. */
function DeviceEditor({
  id,
  device,
  entry,
  services,
  problems,
  onChange,
  onClose,
}: {
  readonly id: string;
  readonly device: SdrDevice | null;
  readonly entry: EntryDraft;
  readonly services: SdrDeviceServices;
  readonly problems: Readonly<Record<string, string>>;
  readonly onChange: (entry: EntryDraft) => void;
  readonly onClose: () => void;
}) {
  const { t } = useI18n();
  const mayControl = useCan('sdr.control');
  const canProbe = mayControl && device !== null && device.detected && device.availability.state === 'free';
  const capabilities = useCapabilities(services.api, id, canProbe);
  const title = device === null ? id : deviceTitle(device, t('sdr.card.unknownModel'));
  return (
    <section className="sdr-editor" aria-labelledby={`sdr-editor-${id}`}>
      <div className="sdr-editor-head">
        <h3 id={`sdr-editor-${id}`} className="sdr-heading">
          {t('sdr.form.title', { name: title })}
        </h3>
        <Button onClick={onClose}>{t('sdr.form.done')}</Button>
      </div>
      {device !== null && <DeviceFacts device={device} />}
      <SdrDeviceForm
        entry={entry}
        onChange={onChange}
        capabilities={capabilities.view}
        onProbe={capabilities.probe}
        probing={capabilities.probing}
        onRetry={capabilities.reload}
        problem={(path) => problemFor(problems, id, path)}
      />
    </section>
  );
}

/**
 * The editor of `sdr.devices` (ADR-018): the detected devices with Refresh, the devices that have
 * an entry (present or not), and the form of the one being edited, generated from its
 * capabilities. The entry key is the device identifier, never typed; the entries are the JSON the
 * server stores, and the section is saved by the form this field belongs to.
 */
export function SdrDevicesEditor({ value, onChange, services, problems }: SdrDevicesEditorProps) {
  const { t, formatDateTime } = useI18n();
  const devices = useSdrDevices(services);
  const [editing, setEditing] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);

  const entries = Object.keys(value);
  const list = devices.status === 'ready' ? devices.list : null;
  const byId = new Map((list?.devices ?? []).map((device) => [device.id, device]));
  const detected = (list?.devices ?? []).filter((device) => device.detected && device.driver !== 'file');

  const setEntry = (id: string, entry: EntryDraft) => {
    onChange({ ...value, [id]: entryToJson(entry) });
  };
  const configure = (device: SdrDevice) => {
    if (!Object.hasOwn(value, device.id)) setEntry(device.id, entryFromJson({}));
    setEditing(device.id);
  };
  const remove = (id: string) => {
    onChange(Object.fromEntries(Object.entries(value).filter(([key]) => key !== id)));
    if (editing === id) setEditing(null);
  };

  const lastScan =
    list?.lastScan === null || list === null
      ? null
      : (() => {
          const date = new Date(list.lastScan);
          return Number.isNaN(date.getTime()) ? list.lastScan : formatDateTime(date, 'utc');
        })();

  return (
    <div className="sdr-devices">
      {devices.status === 'loading' && <LoadingIndicator />}
      {devices.status === 'error' && <ErrorBlock error={devices.error} onRetry={devices.reload} />}
      {devices.status === 'ready' && (
        <SdrDeviceList
          devices={detected}
          refreshing={devices.refreshing}
          outcome={devices.outcome}
          onRefresh={devices.refresh}
          lastScan={lastScan}
          actions={(device) => (
            <Button
              variant={Object.hasOwn(value, device.id) ? 'secondary' : 'primary'}
              onClick={() => {
                configure(device);
              }}
            >
              {Object.hasOwn(value, device.id) ? t('sdr.card.edit') : t('sdr.card.configure')}
            </Button>
          )}
        />
      )}

      <section className="sdr-configured" aria-labelledby="sdr-configured-title">
        <h3 id="sdr-configured-title" className="sdr-heading">
          {t('sdr.configured.title')}
        </h3>
        {entries.length === 0 ? (
          <p className="sdr-unavailable">{t('sdr.configured.empty')}</p>
        ) : (
          <ul className="sdr-cards">
            {entries.map((id) => {
              const device = byId.get(id) ?? null;
              return (
                <li key={id} className="sdr-card" data-device={id}>
                  <div className="sdr-card-head">
                    <span className="sdr-card-name">{device === null ? id : deviceTitle(device, t('sdr.card.unknownModel'))}</span>
                    {hasProblem(problems, id) && (
                      <Badge tone="error" dot={false}>
                        {t('sdr.configured.hasProblems')}
                      </Badge>
                    )}
                  </div>
                  {device === null ? (
                    <p className="sdr-facts">
                      <code>{id}</code>
                    </p>
                  ) : (
                    <DeviceFacts device={device} />
                  )}
                  {device === null ? (
                    <Badge dot={false}>{t('sdr.state.disconnected')}</Badge>
                  ) : (
                    <DeviceStateBadge device={device} />
                  )}
                  <div className="sdr-card-actions">
                    <Button
                      onClick={() => {
                        setEditing(id);
                      }}
                    >
                      {t('sdr.card.edit')}
                    </Button>
                    <Button
                      variant="danger"
                      onClick={() => {
                        setRemoving(id);
                      }}
                    >
                      {t('sdr.configured.remove')}
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {editing !== null && Object.hasOwn(value, editing) && (
        <DeviceEditor
          key={editing}
          id={editing}
          device={byId.get(editing) ?? null}
          entry={entryFromJson(value[editing])}
          services={services}
          problems={problems}
          onChange={(entry) => {
            setEntry(editing, entry);
          }}
          onClose={() => {
            setEditing(null);
          }}
        />
      )}

      <ConfirmDialog
        open={removing !== null}
        title={t('sdr.configured.removeTitle')}
        message={t('sdr.configured.removeText', {
          name: removing === null ? '' : (byId.get(removing) === undefined ? removing : deviceTitle(byId.get(removing) as SdrDevice, t('sdr.card.unknownModel'))),
        })}
        confirmLabel={t('sdr.configured.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => {
          if (removing !== null) remove(removing);
          setRemoving(null);
        }}
      />
    </div>
  );
}
