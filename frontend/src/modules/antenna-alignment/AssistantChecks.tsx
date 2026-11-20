// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { AlignmentSignal, SdrDevice, SdrDeviceStatus } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Badge, type Tone } from '../../components/Badge';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { isOpen, receiverChecks, type Check, type CheckState } from './assistantModel';

const TONES: Record<CheckState, Tone | undefined> = { ok: 'success', info: 'info', warning: 'attention', blocked: 'error' };

/** The state written in words, so the colour of the badge is never the only key. */
const STATE_KEYS: Record<CheckState, TranslationKey> = {
  ok: 'antennaAlignment.assistant.checks.states.ok',
  info: 'antennaAlignment.assistant.checks.states.info',
  warning: 'antennaAlignment.assistant.checks.states.warning',
  blocked: 'antennaAlignment.assistant.checks.states.blocked',
};

/** The checks as a list: what is checked, its state in words and the text that says why. */
export function CheckList({ checks, label }: { readonly checks: readonly Check[]; readonly label: string }) {
  const { t, formatNumber } = useI18n();
  return (
    <ul className="assistant-checks" aria-label={label}>
      {checks.map((check) => (
        <li key={check.id} className="assistant-check" data-testid={`check-${check.id}`} data-state={check.state}>
          <span className="assistant-check-name">{t(`antennaAlignment.assistant.checks.${check.id}.name` as TranslationKey)}</span>
          <Badge tone={TONES[check.state]}>{t(STATE_KEYS[check.state])}</Badge>
          <span className="assistant-check-text">
            {t(
              `antennaAlignment.assistant.checks.${check.id}.${check.variant}` as TranslationKey,
              Object.fromEntries(
                Object.entries(check.params ?? {}).map(([key, value]) => [key, typeof value === 'number' ? formatNumber(value, { maximumFractionDigits: 3 }) : value]),
              ),
            )}
          </span>
        </li>
      ))}
    </ul>
  );
}

export type ReceiverApi = Pick<ApiClient, 'getSdrDevices' | 'getSdrDeviceStatus' | 'getAlignmentSignal'>;

/** The receiver the assistant looks at: the first open one, else the first detected one. */
function chosenDevice(devices: readonly SdrDevice[]): SdrDevice | null {
  const detected = devices.filter((device) => device.detected);
  return detected.find(isOpen) ?? detected[0] ?? null;
}

/** The status and the signal of one receiver; nothing is read without one. */
function useReadings(api: ReceiverApi, deviceId: string | null) {
  const loadStatus = useCallback(
    (signal: AbortSignal): Promise<SdrDeviceStatus | null> => (deviceId === null ? Promise.resolve(null) : api.getSdrDeviceStatus(deviceId, { signal })),
    [api, deviceId],
  );
  const loadSignal = useCallback(
    (signal: AbortSignal): Promise<AlignmentSignal | null> =>
      deviceId === null ? Promise.resolve(null) : api.getAlignmentSignal(deviceId, { signal }),
    [api, deviceId],
  );
  return { status: useRequest(loadStatus), signal: useRequest(loadSignal) };
}

/**
 * The receiver the assistant works with and the checks about it: connected, tuned (through the pipeline or the spectrum) and
 * the Bias-T state. It only reads: nothing is switched.
 */
export function useReceiver(api: ReceiverApi) {
  const loadDevices = useCallback((signal: AbortSignal) => api.getSdrDevices({ signal }), [api]);
  const devices = useRequest(loadDevices);
  const device = devices.data === null ? null : chosenDevice(devices.data.devices);
  const { status, signal } = useReadings(api, device === null ? null : device.id);
  return {
    deviceId: device !== null && isOpen(device) ? device.id : null,
    checks: receiverChecks(device, status.data, signal.data),
    reading: devices.data === null && devices.status === 'loading',
    unread: devices.status === 'error',
  };
}

/** The receiver checks with the safety note of the Bias-T. */
export function ReceiverChecks({ checks, reading, unread }: { readonly checks: readonly Check[]; readonly reading: boolean; readonly unread: boolean }) {
  const { t } = useI18n();
  if (reading) return <LoadingIndicator />;
  return (
    <div data-testid="receiver-checks">
      <CheckList checks={checks} label={t('antennaAlignment.assistant.checks.receiverLabel')} />
      {unread && <p className="field-note">{t('antennaAlignment.assistant.checks.receiverUnread')}</p>}
      <p className="field-note" data-testid="bias-note">
        {t('antennaAlignment.assistant.checks.biasTee.note')}
      </p>
    </div>
  );
}
