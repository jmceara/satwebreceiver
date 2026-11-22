// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import { api, socket } from '../../api';
import { useCan } from '../../app/permissions';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { SdrDevice } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { SdrDeviceList } from '../sdr/SdrDeviceList';
import { useSdrDevices } from '../sdr/useSdrDevices';
import { useCommand } from '../spectrum/useCommand';
import { DeviceDetail, isOpen } from './DeviceDetail';
import type { SdrManagerServices } from './services';

const APPLICATION_SERVICES: SdrManagerServices = { api, socket };

interface DeviceActionsProps {
  readonly services: SdrManagerServices;
  readonly device: SdrDevice;
  readonly selected: boolean;
  readonly onSelect: () => void;
  /** Runs after a connect or a disconnect: the list is read again (the channel repeats it). */
  readonly onChanged: () => void;
}

/** The buttons of one device card: Details, and Connect or Disconnect according to the device's state. */
function DeviceActions({ services, device, selected, onSelect, onChanged }: DeviceActionsProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const connect = useCommand(() => services.api.connectSdrDevice(device.id));
  const disconnect = useCommand(() => services.api.disconnectSdrDevice(device.id));
  const open = isOpen(device);
  // A remote source that is reconnecting is owned: Disconnect cancels the reconnection.
  const held = open || device.availability.lifecycle === 'reconnecting' || device.availability.lifecycle === 'connecting';
  const owner = device.availability.owner;
  const busy = connect.pending || disconnect.pending;
  const canControl = useCan('sdr.control');
  // A Connect to a remote source that does not answer is not a refusal: the source is now reconnecting and its card
  // says why and when the next attempt is.
  const asked = connect.error ?? disconnect.error;
  const failure = isApiClientError(asked) && asked.code === 'device.reconnecting' ? null : asked;
  const name = device.remote?.name ?? device.model ?? device.driver;
  return (
    <>
      <Button
        variant={selected ? 'primary' : 'secondary'}
        aria-pressed={selected}
        aria-label={t('sdrManager.actions.detailsOf', { name })}
        onClick={onSelect}
      >
        {t('sdrManager.actions.details')}
      </Button>
      {canControl && device.detected && !held && (
        <Button
          disabled={busy || owner !== null}
          aria-label={t('sdrManager.actions.connectOf', { name })}
          onClick={() => {
            void connect.run().then(() => {
              onChanged();
            });
          }}
        >
          {connect.pending ? t('sdrManager.actions.connecting') : t('sdrManager.actions.connect')}
        </Button>
      )}
      {canControl && held && (
        <Button
          disabled={busy || owner !== null}
          aria-label={t('sdrManager.actions.disconnectOf', { name })}
          onClick={() => {
            void disconnect.run().then((answer) => {
              if (answer !== null) onChanged();
            });
          }}
        >
          {disconnect.pending ? t('sdrManager.actions.disconnecting') : t('sdrManager.actions.disconnect')}
        </Button>
      )}
      {open && owner !== null && <p className="sdrm-note">{t('sdrManager.actions.ownedNote', { pipeline: owner.pipeline })}</p>}
      {failure !== null && (
        <Alert tone="error" title={t('sdrManager.actions.refusedTitle')}>
          {presentApiError(failure, i18n).message}
        </Alert>
      )}
    </>
  );
}

/** The time of the last scan, in UTC as the configuration screen shows it; `null` before the first scan. */
function scanText(lastScan: string | null, format: (value: Date, reference: 'utc') => string): string | null {
  if (lastScan === null) return null;
  const date = new Date(lastScan);
  return Number.isNaN(date.getTime()) ? lastScan : format(date, 'utc');
}

/**
 * The SDR Manager: the detected devices, and for the one the operator picks its status, what its
 * driver reports it supports and the controls generated from that. The screen holds no device logic:
 * it renders capabilities and forwards commands to the SDR Control API, which answers each refusal
 * with its reason.
 */
export function SdrManagerPage({ services = APPLICATION_SERVICES }: { readonly services?: SdrManagerServices }) {
  const { t, formatDateTime } = useI18n();
  const devices = useSdrDevices(services);
  const [chosen, setChosen] = useState<string | null>(null);

  const header = <PageHeader title={t('modules.sdrManager')} subtitle={t('sdrManager.intro')} />;
  if (devices.status !== 'ready') {
    return (
      <>
        {header}
        {devices.status === 'error' ? <ErrorBlock error={devices.error} onRetry={devices.reload} /> : <LoadingIndicator />}
      </>
    );
  }
  const { list } = devices;
  const selected = list.devices.find((entry) => entry.id === chosen) ?? null;
  return (
    <>
      {header}
      <div className="sdrm-layout">
        <h2 className="sdr-heading">{t('sdrManager.listTitle')}</h2>
        <SdrDeviceList
          devices={list.devices}
          refreshing={devices.refreshing}
          outcome={devices.outcome}
          onRefresh={devices.refresh}
          lastScan={scanText(list.lastScan, formatDateTime)}
          actions={(device) => (
            <DeviceActions
              services={services}
              device={device}
              selected={device.id === selected?.id}
              onSelect={() => {
                setChosen(device.id);
              }}
              onChanged={devices.reload}
            />
          )}
        />
        {selected !== null && <DeviceDetail key={selected.id} services={services} device={selected} />}
      </div>
    </>
  );
}
