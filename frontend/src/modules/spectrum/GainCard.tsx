// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useMemo, useRef, useState } from 'react';

import { presentApiError } from '../../api/present';
import type { SdrCapabilities, SdrDevice, SdrDeviceStatus } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { NEAR_FULL_SCALE_DB } from '../../components/spectrumPlot';
import { useI18n } from '../../i18n/useI18n';
import { AgcControl, GainControls } from '../configuration/SdrDeviceForm';
import { gainModes, type GainDraft } from '../configuration/sdrEntry';
import { draftOfApplied, GAIN_DEBOUNCE_MS, requestOfDraft } from './gain';
import type { SpectrumServices } from './services';
import { useCommand } from './useCommand';

interface GainCardProps {
  readonly services: SpectrumServices;
  readonly device: SdrDevice;
  readonly status: SdrDeviceStatus;
  readonly onStatus: (status: SdrDeviceStatus) => void;
  /** `null` while they are read or when the device never reported them: nothing is guessed. */
  readonly capabilities: SdrCapabilities | null;
  /** The spectrum is close to full scale (the indicator of the analyzer). */
  readonly nearFullScale: boolean;
}

const noProblem = (): undefined => undefined;

/**
 * Gain and AGC of the receiver, generated from its capabilities and applied through the SDR Control
 * API while the spectrum is watched. The values shown are the ones the device reports as applied;
 * a change waits for the control to rest, is sent once and is read back from the answer.
 */
export function GainCard({ services, device, status, onStatus, capabilities, nearFullScale }: GainCardProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const applied = status.settings?.gain;
  const appliedAgc = status.settings?.agc?.mode ?? null;
  const owner = device.availability.owner;

  const change = useCommand((changes: Parameters<SpectrumServices['api']['changeSdrSettings']>[1]) =>
    services.api.changeSdrSettings(device.id, changes),
  );
  const [draft, setDraft] = useState<GainDraft | null>(() => draftOfApplied(applied));
  const [agc, setAgc] = useState<string | null>(appliedAgc);
  // The values follow the device when it reports others (another client, a pipeline, the answer of a command).
  const appliedKey = JSON.stringify([applied ?? null, appliedAgc]);
  const [seen, setSeen] = useState(appliedKey);
  if (seen !== appliedKey) {
    setSeen(appliedKey);
    setDraft(draftOfApplied(applied));
    setAgc(appliedAgc);
  }

  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );
  const { run } = change;
  const send = (changes: Parameters<SpectrumServices['api']['changeSdrSettings']>[1]) => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      void run(changes).then((answer) => {
        if (answer !== null) onStatus(answer);
      });
    }, GAIN_DEBOUNCE_MS);
  };

  const db = useMemo(() => (value: number) => t('sdr.units.db', { value: formatNumber(value) }), [t, formatNumber]);
  if (capabilities === null) return null;

  const hasGain = gainModes(capabilities.gain).length > 0;
  const hasAgc = capabilities.agcModes.length > 0;
  const runtime = capabilities.streamingChanges;
  // While a reception reads the receiver, the station lets the gain and the AGC change live when the device allows
  // it (ADR-029); the frequency stays the reception's.
  const live = owner?.liveSettings ?? [];
  const liveWhileOwned = owner !== null && (live.includes('gain') || live.includes('agc'));
  const refusedByDevice = owner !== null && !liveWhileOwned;
  const locked = refusedByDevice || (!runtime.gain && !runtime.agc);

  return (
    <Card>
      <CardHeader title={t('spectrum.gain.title')} />
      <CardBody>
        <div className="spectrum-controls">
          <p className="spectrum-note">{t('spectrum.gain.help')}</p>
          {refusedByDevice && <p className="spectrum-note">{t('spectrum.gain.ownedHelp', { pipeline: owner.pipeline })}</p>}
          {liveWhileOwned && <p className="spectrum-note">{t('spectrum.gain.liveHelp', { pipeline: owner.pipeline })}</p>}
          {!refusedByDevice && locked && <p className="spectrum-note">{t('spectrum.gain.noRuntime')}</p>}
          {!hasGain && !hasAgc && <p className="spectrum-note">{t('spectrum.gain.unsupported')}</p>}
          <fieldset className="spectrum-gain-controls" disabled={locked}>
            <div className="form-grid">
              {hasGain && draft !== null && (
                <GainControls
                  gain={capabilities.gain}
                  value={draft}
                  problem={noProblem}
                  db={db}
                  onChange={(next) => {
                    setDraft(next);
                    const request = requestOfDraft(next);
                    if (request !== null) send({ gain: request });
                  }}
                />
              )}
              {hasAgc && (
                <AgcControl
                  modes={capabilities.agcModes}
                  value={agc}
                  error={undefined}
                  onChange={(mode) => {
                    setAgc(mode);
                    send({ agc: { mode } });
                  }}
                />
              )}
            </div>
          </fieldset>
          {agc !== null && <p className="spectrum-note">{t('spectrum.gain.agcOnNote')}</p>}
          {change.error !== null && (
            <Alert tone="error" title={t('spectrum.gain.refused')}>
              {presentApiError(change.error, i18n).message}
            </Alert>
          )}
          {nearFullScale && (
            <Alert tone="attention" title={t('spectrum.gain.clipTitle')}>
              {t('spectrum.gain.clipText', { threshold: formatNumber(NEAR_FULL_SCALE_DB, { maximumFractionDigits: 0 }) })}
            </Alert>
          )}
        </div>
      </CardBody>
    </Card>
  );
}
