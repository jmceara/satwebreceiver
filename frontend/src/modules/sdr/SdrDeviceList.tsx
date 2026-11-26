// SPDX-License-Identifier: GPL-3.0-or-later

import { RefreshCw, Usb } from 'lucide-react';
import type { ReactNode } from 'react';

import type { SdrDevice } from '../../api/types';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { EmptyState } from '../../components/EmptyState';
import { Icon } from '../../components/Icon';
import { StateBadge } from '../../components/StateBadge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { RemoteBadge, RemoteFacts, remoteReasonKey } from './remote';
import type { RescanOutcome } from './useSdrDevices';

/**
 * The text of the reason a device is in error: the translation of its code, or the technical text
 * the server sent when the code has none.
 */
export function useDeviceReason(): (device: SdrDevice) => string | null {
  const { t, has } = useI18n();
  return (device) => {
    const reason = device.availability.reason;
    if (reason === null) return null;
    const own = device.remote == null ? null : remoteReasonKey(reason.code);
    if (own !== null) return t(own);
    const key = `sdr.reason.${reason.code.replace('.', '_')}`;
    return has(key) ? t(key as TranslationKey) : reason.message;
  };
}

/** The state of a device as a badge: the standard state, or `Disconnected` for one that is not detected. */
export function DeviceStateBadge({ device }: { readonly device: SdrDevice }) {
  const { t } = useI18n();
  const reasonText = useDeviceReason();
  const { availability } = device;
  if (availability.state === 'disconnected' || availability.standardState === null) {
    return <Badge dot={false}>{t('sdr.state.disconnected')}</Badge>;
  }
  if (availability.standardState === 'Warning' || availability.standardState === 'Error') {
    return <StateBadge state={availability.standardState} reason={reasonText(device) ?? t('sdr.reason.unknown')} />;
  }
  return <StateBadge state={availability.standardState} />;
}

/** The name an operator knows the device by: its model, or its driver when the unit is not detected. */
export function deviceTitle(device: SdrDevice, unknown: string): string {
  // A remote source is known by the name its administrator gave it: its receiver is unknown until it answers.
  if (device.remote != null) return device.remote.name;
  return device.model ?? `${device.driver} (${unknown})`;
}

/** The facts of one device: manufacturer, driver, masked serial, owner and flags. */
export function DeviceFacts({ device }: { readonly device: SdrDevice }) {
  const { t } = useI18n();
  const { availability } = device;
  return (
    <ul className="sdr-facts">
      <li>
        {t('sdr.card.driver')}: <code>{device.driver}</code>
        {device.manufacturer !== null && device.manufacturer !== '' && <> · {device.manufacturer}</>}
      </li>
      {device.remote == null && (
        <li>
          {t('sdr.card.serial')}: {device.serial === null ? t('sdr.card.noSerial') : <code>{device.serial}</code>}
        </li>
      )}
      {availability.owner !== null && (
        <li>{t('sdr.card.owner', { pipeline: availability.owner.pipeline })}</li>
      )}
    </ul>
  );
}

interface SdrDeviceListProps {
  /** The devices to show; the caller decides which (the configuration screen leaves out file sources). */
  readonly devices: readonly SdrDevice[];
  readonly refreshing: boolean;
  readonly outcome: RescanOutcome | null;
  readonly onRefresh: () => void;
  /** Time of the last scan, already formatted; `null` before the first one. */
  readonly lastScan: string | null;
  /** The actions of one card, for example Configure. */
  readonly actions?: ((device: SdrDevice) => ReactNode) | undefined;
  /** What is shown under the actions of one card, for example the result of a test. */
  readonly below?: ((device: SdrDevice) => ReactNode) | undefined;
  /** The heading of the list; *Detected devices* by default. */
  readonly title?: string | undefined;
  /** More cards after the devices, for entries whose device is not listed (`<li className="sdr-card">`). */
  readonly extraCards?: ReactNode;
  /** Whether there is at least one extra card: the list is then not empty. */
  readonly hasExtra?: boolean | undefined;
}

/**
 * The detected devices as cards, with the Refresh button that rescans on demand (disabled with a
 * progress indicator while it runs) and its result or refusal. Written for reuse: the SDR Manager
 * screen shows the same list with its own actions. With no device it says what to check.
 */
export function SdrDeviceList({ devices, refreshing, outcome, onRefresh, lastScan, actions, below, title, extraCards, hasExtra }: SdrDeviceListProps) {
  const { t } = useI18n();
  return (
    <section className="sdr-detected" aria-labelledby="sdr-detected-title">
      <div className="sdr-detected-head">
        <h3 id="sdr-detected-title" className="sdr-heading">
          {title ?? t('sdr.detected.title')}
        </h3>
        <Can permission="sdr.control">
        <Button
          variant="secondary"
          onClick={onRefresh}
          disabled={refreshing}
          aria-busy={refreshing}
        >
          <span className={refreshing ? 'sdr-spin' : undefined}>
            <Icon icon={RefreshCw} />
          </span>
          {refreshing ? t('sdr.detected.refreshing') : t('sdr.detected.refresh')}
        </Button>
        </Can>
      </div>
      <p className="sdr-last-scan">
        {lastScan === null ? t('sdr.detected.neverScanned') : t('sdr.detected.lastScan', { time: lastScan })}
      </p>
      <RescanResult outcome={outcome} />
      {devices.length === 0 && hasExtra !== true ? (
        <>
          <EmptyState icon={Usb} title={t('sdr.detected.emptyTitle')}>
            {t('sdr.detected.emptyText')}
          </EmptyState>
          <NoDeviceChecks />
        </>
      ) : (
        <ul className="sdr-cards">
          {devices.map((device) => (
            <li key={device.id} className="sdr-card" data-device={device.id}>
              <div className="sdr-card-head">
                <span className="sdr-card-name">{deviceTitle(device, t('sdr.card.unknownModel'))}</span>
                <RemoteBadge device={device} />
                {device.simulated && <Badge tone="attention" dot={false}>{t('sdr.card.simulated')}</Badge>}
                {device.configured && <Badge tone="info" dot={false}>{t('sdr.card.configured')}</Badge>}
              </div>
              <DeviceFacts device={device} />
              <RemoteFacts device={device} />
              <DeviceStateBadge device={device} />
              {actions !== undefined && <div className="sdr-card-actions">{actions(device)}</div>}
              {below?.(device)}
            </li>
          ))}
          {extraCards}
        </ul>
      )}
    </section>
  );
}

/** What the last Refresh came to: the changes it found, or why it did not run. */
export function RescanResult({ outcome }: { readonly outcome: RescanOutcome | null }) {
  const { t } = useI18n();
  if (outcome === null) return null;
  switch (outcome.kind) {
    case 'done':
      return (
        <div role="status" className="sdr-result">
          <p>
            {outcome.added === 0 && outcome.removed === 0 && outcome.changed === 0
              ? t('sdr.detected.refreshedNothing')
              : t('sdr.detected.refreshed', { added: outcome.added, removed: outcome.removed })}
          </p>
          {outcome.postponed.length > 0 && (
            <Alert tone="attention" title={t('sdr.detected.postponedTitle')}>
              {t('sdr.detected.postponed', { drivers: outcome.postponed.join(', ') })}
            </Alert>
          )}
        </div>
      );
    case 'refused':
      return (
        <Alert tone="attention" title={t('sdr.detected.notScanned')}>
          {outcome.reason === 'inProgress' ? t('sdr.detected.refusedBusy') : t('sdr.detected.refusedSoon')}
        </Alert>
      );
    case 'failed':
      return (
        <Alert tone="error" title={t('sdr.detected.notScanned')}>
          {t('sdr.detected.refreshFailed')}
        </Alert>
      );
  }
}

/** The checks to make when no device is detected, per platform. */
export function NoDeviceChecks() {
  const { t } = useI18n();
  return (
    <ul className="sdr-checks">
      <li>{t('sdr.detected.checkCable')}</li>
      <li>{t('sdr.detected.checkDriver')}</li>
      <li>{t('sdr.detected.checkPermissionsLinux')}</li>
      <li>{t('sdr.detected.checkPermissionsWindows')}</li>
      <li>{t('sdr.detected.checkGuide')}</li>
    </ul>
  );
}
