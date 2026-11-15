// SPDX-License-Identifier: GPL-3.0-or-later

import { presentApiError } from '../../api/present';
import type { SpectrumConfig, SpectrumInfo } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import type { SpectrumServices } from './services';
import { useCommand } from './useCommand';

/** Spectra per block offered (the platform limits cut the list). */
export const COUNT_CHOICES = [2, 4, 8, 16, 32, 64, 128, 256];
/** Time constants offered, milliseconds. */
export const TIME_CONSTANT_CHOICES = [100, 250, 500, 1000, 2000, 5000, 10_000, 30_000];

const MODE_KEYS = {
  off: 'spectrum.average.modes.off',
  block: 'spectrum.average.modes.block',
  exponential: 'spectrum.average.modes.exponential',
} as const;

function withCurrent(choices: readonly number[], current: number, min: number, max: number): number[] {
  const inRange = choices.filter((value) => value >= min && value <= max);
  return inRange.includes(current) ? inRange : [...inRange, current].sort((a, b) => a - b);
}

interface AverageCardProps {
  readonly services: SpectrumServices;
  readonly deviceId: string;
  readonly spectrum: SpectrumInfo | null;
  /** The spectrum resource after a change (the screen keeps it). */
  readonly onChanged: (info: SpectrumInfo) => void;
  /** Noise floor estimate the server sent with the last frame, dBFS. */
  readonly noiseFloorDb: number | null;
}

/** Averaging of the spectra on the receiver (mode and parameter) and the noise floor it measures. */
export function AverageCard({ services, deviceId, spectrum, onChanged, noiseFloorDb }: AverageCardProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const change = useCommand((patch: Partial<SpectrumConfig>) => services.api.changeSpectrum(deviceId, patch));
  const apply = (patch: Partial<SpectrumConfig>) => {
    void change.run(patch).then((answer) => {
      if (answer !== null) onChanged(answer);
    });
  };
  const config = spectrum?.config;
  const limits = spectrum?.limits;

  return (
    <Card>
      <CardHeader title={t('spectrum.average.title')} />
      <CardBody>
        <div className="spectrum-controls">
          <p className="spectrum-note">{t('spectrum.average.help')}</p>
          {config !== undefined && limits !== undefined && (
            <div className="form-grid">
              <Field label={t('spectrum.average.mode')}>
                {(control) => (
                  <Select
                    {...control}
                    value={config.averageMode}
                    disabled={change.pending}
                    onChange={(event) => {
                      apply({ averageMode: event.target.value });
                    }}
                  >
                    {limits.averageModes.map((mode) => (
                      <option key={mode} value={mode}>
                        {mode in MODE_KEYS ? t(MODE_KEYS[mode as keyof typeof MODE_KEYS]) : mode}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              {config.averageMode === 'block' && (
                <Field label={t('spectrum.average.count')} help={t('spectrum.average.countHelp')}>
                  {(control) => (
                    <Select
                      {...control}
                      value={config.averageCount}
                      disabled={change.pending}
                      onChange={(event) => {
                        apply({ averageCount: Number(event.target.value) });
                      }}
                    >
                      {withCurrent(COUNT_CHOICES, config.averageCount, limits.averageCountMin, limits.averageCountMax).map(
                        (count) => (
                          <option key={count} value={count}>
                            {formatNumber(count)}
                          </option>
                        ),
                      )}
                    </Select>
                  )}
                </Field>
              )}
              {config.averageMode === 'exponential' && (
                <Field label={t('spectrum.average.timeConstant')} help={t('spectrum.average.timeConstantHelp')}>
                  {(control) => (
                    <Select
                      {...control}
                      value={config.averageTimeConstantMs}
                      disabled={change.pending}
                      onChange={(event) => {
                        apply({ averageTimeConstantMs: Number(event.target.value) });
                      }}
                    >
                      {withCurrent(
                        TIME_CONSTANT_CHOICES,
                        config.averageTimeConstantMs,
                        limits.averageTimeConstantMinMs,
                        limits.averageTimeConstantMaxMs,
                      ).map((ms) => (
                        <option key={ms} value={ms}>
                          {t('spectrum.units.ms', { value: formatNumber(ms) })}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
              )}
            </div>
          )}
          <p className="spectrum-note">
            {noiseFloorDb === null
              ? t('spectrum.average.noiseFloorNone')
              : t('spectrum.average.noiseFloor', {
                  value: formatNumber(noiseFloorDb, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
                })}
          </p>
          {change.error !== null && (
            <Alert tone="error" title={t('spectrum.average.refused')}>
              {presentApiError(change.error, i18n).message}
            </Alert>
          )}
        </div>
      </CardBody>
    </Card>
  );
}
