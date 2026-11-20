// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { presentApiError } from '../../api/present';
import type { FrameQuality, QualityLevel } from '../../api/spectrumFrame';
import type { SignalQualityInfo } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge, type Tone } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import type { Marker, NamedMarker } from './markers';
import { DEFAULT_BAND_WIDTH_HZ, bandBetweenMarkers, bandFor, parseNumber, widthAccepted, type BandSource } from './quality';
import type { SpectrumServices } from './services';
import { useCommand } from './useCommand';

const LEVEL_KEYS = {
  none: 'spectrum.quality.levels.none',
  weak: 'spectrum.quality.levels.weak',
  usable: 'spectrum.quality.levels.usable',
  good: 'spectrum.quality.levels.good',
} as const;

const LEVEL_TONES: Record<QualityLevel, Tone | undefined> = {
  none: undefined,
  weak: 'attention',
  usable: 'info',
  good: 'success',
};

interface QualityCardProps {
  readonly services: SpectrumServices;
  readonly deviceId: string;
  /** The markers placed on the spectrum (a band can be taken between A and B). */
  readonly markers: readonly Marker[];
  /** The downlink of the selected satellite profile. */
  readonly profile: readonly NamedMarker[];
  /** The measurement the server sent with the last frame; null while there is none. */
  readonly quality: FrameQuality | null;
  /** Whether frames are arriving (a stale or paused stream shows no live values). */
  readonly live: boolean;
}

function sourceValue(source: BandSource): string {
  return source.kind === 'profile' ? `profile:${String(source.index)}` : source.kind;
}

function parseSource(value: string): BandSource {
  if (value.startsWith('profile:')) return { kind: 'profile', index: Number(value.slice('profile:'.length)) };
  return value === 'markers' ? { kind: 'markers' } : { kind: 'custom' };
}

/**
 * Signal quality of a band of the spectrum: SNR, channel power, noise density and occupied bandwidth,
 * calculated by the receiver from the averaged spectrum (task 055). Every value is an estimate from the
 * spectrum, not a hardware measurement and not a sign that a decoder will lock.
 */
export function QualityCard({ services, deviceId, markers, profile, quality, live }: QualityCardProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const [source, setSource] = useState<BandSource>({ kind: 'markers' });
  const [widthText, setWidthText] = useState(String(DEFAULT_BAND_WIDTH_HZ / 1000));
  const [centerText, setCenterText] = useState('');
  const load = useCallback((signal: AbortSignal) => services.api.getSignalQuality(deviceId, { signal }), [services, deviceId]);
  const info = useRequest(load);
  const [changed, setChanged] = useState<SignalQualityInfo | null>(null);
  const current = changed ?? info.data;
  const select = useCommand((band: { centerHz: number; bandwidthHz: number }) => services.api.setQualityBand(deviceId, band));
  const clear = useCommand(() => services.api.clearQualityBand(deviceId));

  const typedWidth = parseNumber(widthText);
  const widthHz = typedWidth === null ? null : typedWidth * 1000;
  const typedCenter = parseNumber(centerText);
  const centerHz = typedCenter === null ? null : typedCenter * 1e6;
  const band = bandFor(source, markers, profile, centerHz, widthHz);
  const needsWidth = source.kind !== 'markers';
  const widthOk = !needsWidth || widthAccepted(widthHz);
  const canApply = band !== null && widthOk && !select.pending;
  const selected = current?.band ?? null;
  const thresholds = current?.thresholds;

  const one = { minimumFractionDigits: 1, maximumFractionDigits: 1 } as const;
  const four = { minimumFractionDigits: 4, maximumFractionDigits: 4 } as const;
  const khz = (hertz: number) => t('spectrum.units.khz', { value: formatNumber(hertz / 1000, one) });
  const mhz = (hertz: number) => t('spectrum.units.mhz', { value: formatNumber(hertz / 1e6, four) });
  const db = (value: number) => t('spectrum.units.db', { value: formatNumber(value, one) });
  const dbfs = (value: number) => t('spectrum.units.dbfs', { value: formatNumber(value, one) });

  const apply = () => {
    if (band === null) return;
    void select.run(band).then((answer) => {
      if (answer !== null) setChanged(answer);
    });
  };
  const stop = () => {
    void clear.run().then((answer) => {
      if (answer !== null) setChanged(answer);
    });
  };
  const failure = select.error ?? clear.error ?? null;

  return (
    <Card>
      <CardHeader title={t('spectrum.quality.title')} actions={<Badge tone="identity">{t('spectrum.quality.estimate')}</Badge>} />
      <CardBody>
        <div className="spectrum-controls">
          <p className="spectrum-note">{t('spectrum.quality.help')}</p>
          <div className="form-grid">
            <Field label={t('spectrum.quality.source')}>
              {(control) => (
                <Select
                  {...control}
                  value={sourceValue(source)}
                  onChange={(event) => {
                    setSource(parseSource(event.target.value));
                  }}
                >
                  <option value="markers">{t('spectrum.quality.sourceMarkers')}</option>
                  {profile.map((entry, index) => (
                    <option key={`${entry.name}:${String(entry.frequencyHz)}`} value={`profile:${String(index)}`}>
                      {t('spectrum.quality.sourceProfile', { name: entry.name, frequency: formatNumber(entry.frequencyHz / 1e6, four) })}
                    </option>
                  ))}
                  <option value="custom">{t('spectrum.quality.sourceCustom')}</option>
                </Select>
              )}
            </Field>
            {source.kind === 'custom' && (
              <Field label={t('spectrum.quality.center')}>
                {(control) => (
                  <Input
                    {...control}
                    inputMode="decimal"
                    value={centerText}
                    onChange={(event) => {
                      setCenterText(event.target.value);
                    }}
                  />
                )}
              </Field>
            )}
            {needsWidth && (
              <Field
                label={t('spectrum.quality.width')}
                help={source.kind === 'profile' ? t('spectrum.quality.widthProfileHelp') : t('spectrum.quality.widthHelp')}
                error={widthOk ? undefined : t('spectrum.quality.widthInvalid')}
              >
                {(control) => (
                  <Input
                    {...control}
                    inputMode="decimal"
                    value={widthText}
                    onChange={(event) => {
                      setWidthText(event.target.value);
                    }}
                  />
                )}
              </Field>
            )}
          </div>
          {source.kind === 'markers' && bandBetweenMarkers(markers) === null && (
            <p className="spectrum-note">{t('spectrum.quality.needMarkers')}</p>
          )}
          <Can permission="spectrum.control">
          <div className="marker-actions">
            <Button variant="primary" disabled={!canApply} onClick={apply}>
              {t('spectrum.quality.apply')}
            </Button>
            <Button disabled={selected === null || clear.pending} onClick={stop}>
              {t('spectrum.quality.clear')}
            </Button>
          </div>
          </Can>
          {failure !== null && (
            <Alert tone="error" title={t('spectrum.quality.refused')}>
              {presentApiError(failure, i18n).message}
            </Alert>
          )}
          {selected !== null && (
            <p className="spectrum-note">
              {t('spectrum.quality.selected', { center: mhz(selected.centerHz), width: khz(selected.bandwidthHz) })}
            </p>
          )}
          {selected !== null && quality === null && (
            <p className="spectrum-note">{live ? t('spectrum.quality.unmeasurable') : t('spectrum.quality.waiting')}</p>
          )}
          {selected !== null && quality !== null && (
            <>
              <dl className="spectrum-readout" aria-label={t('spectrum.quality.readoutLabel')}>
                <div>
                  <dt>{t('spectrum.quality.indicator')}</dt>
                  <dd>
                    <Badge tone={LEVEL_TONES[quality.level]}>{t(LEVEL_KEYS[quality.level])}</Badge>
                  </dd>
                </div>
                <div>
                  <dt>{t('spectrum.quality.snr')}</dt>
                  <dd>{db(quality.snrDb)}</dd>
                </div>
                <div>
                  <dt>{t('spectrum.quality.channelPower')}</dt>
                  <dd>{dbfs(quality.channelPowerDbfs)}</dd>
                </div>
                <div>
                  <dt>{t('spectrum.quality.noisePower')}</dt>
                  <dd>{dbfs(quality.noisePowerDbfs)}</dd>
                </div>
                <div>
                  <dt>{t('spectrum.quality.noiseDensity')}</dt>
                  <dd>{t('spectrum.units.dbfsHz', { value: formatNumber(quality.noiseDensityDbfsHz, one) })}</dd>
                </div>
                <div>
                  <dt>{t('spectrum.quality.occupied')}</dt>
                  <dd>{quality.occupiedBandwidthHz === null ? t('spectrum.quality.occupiedNone') : khz(quality.occupiedBandwidthHz)}</dd>
                </div>
              </dl>
              <p className="spectrum-note">
                {t('spectrum.quality.measured', { center: mhz(quality.bandCenterHz), width: khz(quality.bandwidthHz) })}
              </p>
            </>
          )}
          {thresholds !== undefined && (
            <p className="spectrum-note">
              {t('spectrum.quality.thresholds', {
                weak: formatNumber(thresholds.weakSnrDb),
                usable: formatNumber(thresholds.usableSnrDb),
                good: formatNumber(thresholds.goodSnrDb),
              })}
            </p>
          )}
        </div>
      </CardBody>
    </Card>
  );
}
