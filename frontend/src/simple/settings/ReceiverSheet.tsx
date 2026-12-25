// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useState } from 'react';

import type { SdrDevice } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import type { TranslationKey } from '../../i18n/catalog';
import { receiverBlock } from '../../modules/configuration/simpleSetup';
import { SimpleIcon } from '../icons';
import { SimpleNote } from '../pieces';
import { SimpleSheet } from '../SimpleSheet';
import { useStation } from '../useStation';
import type { ReceiverRefusal } from './stationDocument';
import { useReceiverName } from './texts';
import { FailureNote, useSaving } from './useSaving';

type ReceiverState = 'ready' | 'busy' | 'otherReception' | 'failed';

const STATE_KEY: Record<ReceiverState, TranslationKey> = {
  ready: 'simpleApp.receiver.foundReady',
  busy: 'simpleApp.receiver.busy',
  otherReception: 'simpleApp.receiver.otherReception',
  failed: 'simpleApp.receiver.failed',
};
const HELP_KEY: Record<Exclude<ReceiverState, 'ready'>, TranslationKey> = {
  busy: 'simpleApp.receiver.busyHelp',
  otherReception: 'simpleApp.receiver.otherReceptionHelp',
  failed: 'simpleApp.receiver.failedHelp',
};

/** The receivers the station found: one, several, none, or one that another program holds. */
export function ReceiverSheet({
  needsSatellite,
  onChooseSatellite,
  onUse,
  onClose,
  onSaved,
}: {
  /** What the receiver must be set to depends on the satellite: it is chosen first. */
  readonly needsSatellite: boolean;
  readonly onChooseSatellite: () => void;
  readonly onUse: (device: SdrDevice) => Promise<ReceiverRefusal | null>;
  readonly onClose: () => void;
  readonly onSaved: () => void;
}) {
  const { t } = useI18n();
  const { device: current } = useStation();
  const [chosen, setChosen] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<ReceiverRefusal | null>(null);

  const receivers = useReceivers(chosen);
  const { found, selected } = receivers;

  const saving = useSaving(() => {
    onSaved();
  });
  const use = () => {
    if (selected === null) return;
    if (selected.id === current?.id) {
      onClose();
      return;
    }
    setRefusal(null);
    void saving.run(async () => {
      const answer = await onUse(selected);
      setRefusal(answer);
      if (answer !== null) throw new RefusedReceiver();
    });
  };

  return (
    <SimpleSheet
      title={t('simpleApp.receiver.title')}
      onClose={onClose}
      footer={
        <button type="button" className="sm-btn sm-primary" disabled={selected === null || needsSatellite || saving.busy} onClick={use}>
          {t(saving.busy ? 'simpleApp.saving' : 'simpleApp.receiver.use')}
        </button>
      }
    >
      <ReceiverFields
        receivers={receivers}
        onChoose={(id) => {
          setChosen(id);
          setRefusal(null);
        }}
      />
      {needsSatellite && found.length > 0 && (
        <SimpleNote
          tone="info"
          icon="satellite"
          title={t('simpleApp.receiver.satelliteFirstTitle')}
          action={
            <button type="button" className="sm-btn" onClick={onChooseSatellite}>
              {t('simpleApp.receiver.chooseSatellite')}
            </button>
          }
        >
          {t('simpleApp.receiver.satelliteFirstText')}
        </SimpleNote>
      )}
      {refusal !== null ? (
        <SimpleNote tone="bad" icon="warning" title={t(`simpleApp.receiver.refusal.${refusal}Title`)} alert>
          {t(`simpleApp.receiver.refusal.${refusal}Text`)}
        </SimpleNote>
      ) : (
        <FailureNote failure={saving.failure} />
      )}
    </SimpleSheet>
  );
}

/** The receivers the station found, what can be done with each and the one that is chosen. */
export function useReceivers(chosen: string | null) {
  const { devices, reception, device: current } = useStation();
  const list = devices.status === 'ready' ? devices.list : null;
  const stateOf = (device: SdrDevice): ReceiverState => {
    const block = receiverBlock(device, list?.drivers ?? []);
    if (block === null || (block.kind === 'inUse' && (block.pipeline === null || block.pipeline === reception?.name))) return 'ready';
    if (block.kind === 'inUse') return 'otherReception';
    return device.availability.reason?.code === 'sdr.device_busy' ? 'busy' : 'failed';
  };
  const found = (list?.devices ?? []).filter((device) => {
    const block = receiverBlock(device, list?.drivers ?? []);
    return device.detected && device.driver !== 'file' && block?.kind !== 'driver';
  });
  const usable = found.filter((device) => stateOf(device) === 'ready');
  const selected = usable.find((device) => device.id === chosen) ?? usable.find((device) => device.id === current?.id) ?? usable[0] ?? null;

  return { devices, list, found, selected, stateOf };
}

/** The receivers themselves, in the first run and in *Settings*. */
export function ReceiverFields({ receivers, onChoose }: { readonly receivers: ReturnType<typeof useReceivers>; readonly onChoose: (id: string) => void }) {
  const { t } = useI18n();
  const nameOf = useReceiverName();
  const group = useId();
  const { devices, list, found, selected, stateOf } = receivers;
  const again = devices.status === 'ready' && (
    <button type="button" className="sm-btn" disabled={devices.refreshing} onClick={devices.refresh}>
      <SimpleIcon name="find" />
      <span>{t(devices.refreshing ? 'simpleApp.receiver.searching' : 'simpleApp.receiver.searchAgain')}</span>
    </button>
  );
  const one = found.length === 1 ? found[0] : undefined;
  const oneState = one === undefined ? null : stateOf(one);

  return (
    <>
      {devices.status === 'loading' && <p role="status">{t('simpleApp.receiver.searching')}</p>}
      {devices.status === 'error' && (
        <SimpleNote tone="bad" icon="warning" title={t('simpleApp.failure.title')}>
          {t('simpleApp.failure.noAnswer')}
        </SimpleNote>
      )}
      {list !== null && found.length === 0 && (
        <>
          <SimpleNote tone="warn" icon="usb" title={t('simpleApp.receiver.noneTitle')}>
            {t('simpleApp.receiver.noneText')}
          </SimpleNote>
          <div className="sm-box">
            <ol className="sm-steps">
              <li>{t('simpleApp.receiver.step1')}</li>
              <li>{t('simpleApp.receiver.step2')}</li>
              <li>{t('simpleApp.receiver.step3')}</li>
            </ol>
          </div>
          {again}
        </>
      )}
      {one !== undefined && oneState !== null && (
        <>
          <div className="sm-box sm-device">
            <span className="sm-device-mark">
              <SimpleIcon name="usb" />
            </span>
            <div>
              <b>{nameOf(one)}</b>
              <div className={oneState === 'ready' ? 'sm-device-state sm-ok' : 'sm-device-state sm-warn'}>{t(STATE_KEY[oneState])}</div>
            </div>
          </div>
          {oneState !== 'ready' && (
            <>
              <p>{t(HELP_KEY[oneState])}</p>
              {again}
            </>
          )}
        </>
      )}
      {found.length > 1 && (
        <fieldset className="sm-group">
          <legend>{found.length === 2 ? t('simpleApp.receiver.foundTwo') : t('simpleApp.receiver.foundMany', { number: found.length })}</legend>
          {found.map((device) => {
            const state = stateOf(device);
            return (
              <label key={device.id} className="sm-choice">
                <input
                  type="radio"
                  name={group}
                  value={device.id}
                  disabled={state !== 'ready'}
                  checked={selected?.id === device.id}
                  onChange={() => {
                    onChoose(device.id);
                  }}
                />
                <div>
                  <b>{nameOf(device)}</b>
                  <p>{t(state === 'ready' ? 'simpleApp.receiver.ready' : STATE_KEY[state])}</p>
                </div>
              </label>
            );
          })}
        </fieldset>
      )}
    </>
  );
}

/** Ends the save of a receiver that cannot be used: its own note says why. */
export class RefusedReceiver extends Error {}
