// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import type { SdrDevice, SdrDeviceStatus, SdrReason, SdrRemoteServer } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/** The name an operator knows a protocol by. */
export function protocolName(protocol: string): string {
  if (protocol === 'rtltcp') return 'rtl_tcp';
  if (protocol === 'spyserver') return 'SpyServer';
  return protocol;
}

/** `host:port`, with an IPv6 address in brackets. */
export function addressOf(host: string, port: number): string {
  const bare = host.replace(/^\[|\]$/g, '');
  return bare.includes(':') ? `[${bare}]:${String(port)}` : `${bare}:${String(port)}`;
}

/** What a remote source is doing, for the one line that says it. */
export type RemoteState = 'cannotOpen' | 'connecting' | 'connected' | 'reconnecting' | 'waiting' | 'failed' | 'idle';

/** The state of a remote source from its list entry; `null` for a device that is not one. */
export function remoteStateOf(device: SdrDevice): RemoteState | null {
  const remote = device.remote;
  if (remote === undefined || remote === null) return null;
  if (remote.driverState !== 'Available') return 'cannotOpen';
  switch (device.availability.lifecycle) {
    case 'connecting':
      return 'connecting';
    case 'connected':
    case 'streaming':
      return 'connected';
    case 'reconnecting':
      return 'reconnecting';
    case 'failed':
    case 'lost':
      return 'failed';
    default:
      return remote.unreachable === null ? 'idle' : 'waiting';
  }
}

/**
 * The codes that mean something else for a remote source than for a unit on USB: a server that is busy or silent is not
 * a dongle open in another program, and a lost connection is not an unplugged cable.
 */
export function remoteReasonKey(code: string): TranslationKey | null {
  if (code === 'sdr.device_busy') return 'sdr.remote.busy';
  if (code === 'sdr.device_disconnected') return 'sdr.remote.disconnected';
  return null;
}

/**
 * The text of a reason in plain words: the translation of its code, or the technical text the server sent when the code
 * has none.
 */
export function useReasonText(remote: boolean): (reason: SdrReason | null) => string | null {
  const { t, has } = useI18n();
  return (reason) => {
    if (reason === null) return null;
    const own = remote ? remoteReasonKey(reason.code) : null;
    if (own !== null) return t(own);
    const key = `sdr.reason.${reason.code.replace('.', '_')}`;
    return has(key) ? t(key as TranslationKey) : reason.message;
  };
}

/**
 * The whole seconds left to a moment the server announced as `milliseconds` from when the message came. It counts down
 * on its own, without a message for each second, and starts again when the server announces another moment.
 */
export function useCountdown(milliseconds: number | null, key: string): number | null {
  const [clock, setClock] = useState<{ readonly deadline: number; readonly now: number; readonly key: string } | null>(null);
  useEffect(() => {
    if (milliseconds === null) return undefined;
    const start = Date.now();
    const deadline = start + milliseconds;
    const timer = setInterval(() => {
      setClock({ deadline, now: Date.now(), key });
    }, 500);
    return () => {
      clearInterval(timer);
    };
  }, [milliseconds, key]);
  if (milliseconds === null) return null;
  // Until the first tick of this announcement, the time the server announced.
  if (clock?.key !== key || clock.deadline - clock.now > milliseconds) return Math.ceil(milliseconds / 1000);
  return Math.max(0, Math.ceil((clock.deadline - clock.now) / 1000));
}

function receiverText(server: SdrRemoteServer): string {
  return [server.manufacturer, server.model].filter((part) => part !== '').join(' ');
}

/** The data rate in megabits per second, as the link carries it. */
export function useMegabits(): (bytesPerSecond: number) => string {
  const { t, formatNumber } = useI18n();
  return (bytesPerSecond) => t('sdr.units.mbps', { value: formatNumber((bytesPerSecond * 8) / 1e6, { maximumFractionDigits: 1 }) });
}

/** The small badge that marks a device as a remote source, with its protocol. */
export function RemoteBadge({ device }: { readonly device: SdrDevice }) {
  const { t } = useI18n();
  if (device.remote === undefined || device.remote === null) return null;
  return (
    <Badge tone="identity" dot={false}>
      {t('sdr.remote.badge', { protocol: protocolName(device.remote.protocol) })}
    </Badge>
  );
}

interface RemoteFactsProps {
  readonly device: SdrDevice;
  /** The status of the device when the screen has it: the time to the next attempt is then the latest one. */
  readonly status?: SdrDeviceStatus | null | undefined;
}

/**
 * Where a remote source is and how it is doing: protocol, host and port, whether it is connected, reconnecting (with
 * the attempt, the last failure in plain words and the time to the next one) or waiting, and the warning of a server
 * that now serves another receiver (the measured data rate and the read-only notice are [`RemoteLive`]'s). Nothing here claims a remote feature the build cannot open: such a source shows the standard
 * state of its driver.
 */
export function RemoteFacts({ device, status }: RemoteFactsProps) {
  const { t, formatNumber } = useI18n();
  const reasonText = useReasonText(true);
  const remote = device.remote;
  const nextMs = status?.remote?.nextAttemptInMs ?? remote?.nextAttemptInMs ?? null;
  const attempt = remote?.attempt ?? status?.reconnectAttempts ?? 0;
  const countdown = useCountdown(nextMs, `${device.id}:${String(attempt)}:${String(nextMs)}`);
  const state = remoteStateOf(device);
  if (remote === undefined || remote === null || state === null) return null;
  const failure = reasonText(device.availability.reason ?? remote.unreachable);
  const driverReason = reasonText(remote.driverReason);
  const changed = device.availability.reason?.code === 'device.identity_changed';
  return (
    <>
      <ul className="sdr-facts">
        <li>
          {t('sdr.remote.address')}: <code>{addressOf(remote.host, remote.port)}</code> · {protocolName(remote.protocol)}
        </li>
        <li data-testid="remote-state">
          {state === 'cannotOpen' && (
            <>
              <Badge dot={false}>{remote.driverState}</Badge>{' '}
              {driverReason ?? t('sdr.remote.cannotOpen', { protocol: protocolName(remote.protocol) })}
            </>
          )}
          {state === 'connecting' && t('sdr.remote.state.connecting')}
          {state === 'connected' && t('sdr.remote.state.connected')}
          {state === 'reconnecting' &&
            (countdown === null || countdown === 0
              ? t('sdr.remote.state.reconnectingNow', { attempt: formatNumber(attempt) })
              : t('sdr.remote.state.reconnecting', {
                  attempt: formatNumber(attempt),
                  seconds: formatNumber(countdown),
                }))}
          {state === 'waiting' && t('sdr.remote.state.waiting')}
          {state === 'failed' && t('sdr.remote.state.failed')}
          {state === 'idle' && t('sdr.remote.state.idle')}
        </li>
        {failure !== null && (state === 'reconnecting' || state === 'waiting' || state === 'failed') && (
          <li>{t('sdr.remote.lastFailure', { reason: failure })}</li>
        )}
        {remote.server !== null && (
          <li>{t('sdr.remote.receiver', { receiver: receiverText(remote.server) })}</li>
        )}
      </ul>
      {changed && (
        <Alert tone="attention" title={t('sdr.remote.identityChangedTitle')}>
          {t('sdr.remote.identityChanged', {
            receiver: remote.server === null ? t('sdr.remote.anotherReceiver') : receiverText(remote.server),
          })}
        </Alert>
      )}
    </>
  );
}

/** The data rate a connected remote source receives, in megabits per second; `—` while it is not measured. */
export function ReceivedRate({ status }: { readonly status: SdrDeviceStatus }) {
  const megabits = useMegabits();
  const bytes = status.remote?.receivedBytesPerSecond ?? null;
  return <>{bytes === null ? '—' : megabits(bytes)}</>;
}

/**
 * What only the status knows of a remote source: the data it receives, and the notice that another client controls the
 * receiver (a SpyServer), whose values are then the server's.
 */
export function RemoteLive({ device, status }: { readonly device: SdrDevice; readonly status: SdrDeviceStatus }) {
  const { t } = useI18n();
  if (device.remote === undefined || device.remote === null) return null;
  const connected = device.availability.lifecycle === 'connected' || device.availability.lifecycle === 'streaming';
  return (
    <>
      {connected && (
        <p className="sdr-note">
          {t('sdr.remote.throughput')}: <ReceivedRate status={status} />
        </p>
      )}
      {status.readOnly === true && <ReadOnlyNotice />}
    </>
  );
}

/** The badge and the reason a SpyServer controlled by another client is read only. */
export function ReadOnlyNotice() {
  const { t } = useI18n();
  return (
    <Alert tone="attention" title={t('sdr.remote.readOnlyTitle')}>
      <Badge tone="attention" dot={false}>
        {t('sdr.remote.readOnlyBadge')}
      </Badge>{' '}
      {t('sdr.remote.readOnlyText')}
    </Alert>
  );
}
