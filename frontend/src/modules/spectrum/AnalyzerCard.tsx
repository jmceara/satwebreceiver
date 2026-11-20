// SPDX-License-Identifier: GPL-3.0-or-later

import { Pause, Play } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';

import { WaterfallHistory } from '../../components/waterfallPlot';

import { presentApiError } from '../../api/present';
import type { SdrDevice, SdrDeviceStatus, SpectrumConfig, SpectrumInfo } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { FrequencyInput } from '../../components/FrequencyInput';
import { Icon } from '../../components/Icon';
import { Select } from '../../components/Select';
import { SpectrumCanvas } from '../../components/SpectrumCanvas';
import {
  DEFAULT_SCALE,
  frequencyWindow,
  NEAR_FULL_SCALE_DB,
  RANGE_LIMITS,
  REFERENCE_LIMITS,
  type PowerScale,
} from '../../components/spectrumPlot';
import { useI18n } from '../../i18n/useI18n';
import { acceptsFrequency } from './firstConfig';
import { GainCard } from './GainCard';
import { MarkerOverlay } from './MarkerOverlay';
import { MarkersCard, useMarkers } from './MarkersCard';
import { profileMarkersOf, type NamedMarker } from './markers';
import { PeakHold } from './peakHold';
import { AverageCard } from './AverageCard';
import { QualityCard } from './QualityCard';
import { PeakHoldCard } from './PeakHoldCard';
import type { SpectrumServices } from './services';
import { useCommand } from './useCommand';
import { useSpectrumStream, type StreamState } from './useSpectrumStream';
import { WaterfallCard } from './WaterfallCard';

const REFERENCE_CHOICES = [20, 10, 0, -10, -20, -30, -40, -50, -60].filter(
  (value) => value >= REFERENCE_LIMITS.min && value <= REFERENCE_LIMITS.max,
);
const RANGE_CHOICES = [40, 60, 80, 100, 120, 140].filter((value) => value >= RANGE_LIMITS.min && value <= RANGE_LIMITS.max);
const RATE_CHOICES = [1, 2, 5, 10, 15, 20, 30, 60];

/** Powers of two from the smallest to the largest FFT the platform allows. */
function fftSizes(min: number, max: number): number[] {
  const sizes: number[] = [];
  for (let size = 1; size <= max; size *= 2) {
    if (size >= min) sizes.push(size);
  }
  return sizes;
}

/** Options of a select, always including the value in force even if it is not a usual choice. */
function withCurrent(choices: readonly number[], current: number): number[] {
  return choices.includes(current) ? [...choices] : [...choices, current].sort((a, b) => a - b);
}

/** Frames per second the receiver publishes: a block average publishes one frame per block. */
function publishedRate(spectrum: SpectrumInfo | null): number | null {
  if (spectrum === null) return null;
  const { framesPerSecond, averageMode, averageCount } = spectrum.config;
  return averageMode === 'block' ? framesPerSecond / averageCount : framesPerSecond;
}

const STATE_KEYS = {
  idle: 'spectrum.stream.idle',
  waiting: 'spectrum.stream.waiting',
  live: 'spectrum.stream.live',
  stale: 'spectrum.stream.stale',
  refused: 'spectrum.stream.refused',
} as const satisfies Record<StreamState, string>;

interface AnalyzerCardProps {
  readonly services: SpectrumServices;
  readonly device: SdrDevice;
  readonly status: SdrDeviceStatus;
  readonly onStatus: (status: SdrDeviceStatus) => void;
  /** Overrides the markers of the selected satellite profile (tests); by default they come from the Satellite Manager selection. */
  readonly profileMarkers?: readonly NamedMarker[];
}

/** The live spectrum of a connected, configured device with its controls. */
export function AnalyzerCard({ services, device, status, onStatus, profileMarkers }: AnalyzerCardProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const { api, socket } = services;
  const settings = status.settings;

  const [paused, setPaused] = useState(false);
  const [scale, setScale] = useState<PowerScale>(DEFAULT_SCALE);
  // The one subscription of the connection feeds the spectrum (latest frame) and the waterfall (every frame).
  const [history] = useState(() => new WaterfallHistory());
  const [hold] = useState(() => new PeakHold());
  const [holdEnabled, setHoldEnabled] = useState(false);
  const { frameRef, readout } = useSpectrumStream(socket, device.id, !paused, undefined, (frame) => {
    history.push(frame);
    if (hold.collecting) hold.update(frame);
  });

  const markers = useMarkers(frameRef);
  // The downlink of the profile selected in the Satellite Manager; a failed request just shows no profile markers.
  const loadSatellites = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const satellites = useRequest(loadSatellites).data;
  const selected = useMemo(() => profileMarkers ?? profileMarkersOf(satellites), [profileMarkers, satellites]);

  const loadInfo = useCallback((signal: AbortSignal) => api.getSpectrum(device.id, { signal }), [api, device.id]);
  const info = useRequest(loadInfo);
  const [changed, setChanged] = useState<SpectrumInfo | null>(null);
  const spectrum = changed?.device === device.id ? changed : info.data;
  const loadCapabilities = useCallback(
    (signal: AbortSignal) => api.getSdrCapabilities(device.id, { signal }),
    [api, device.id],
  );
  const capabilities = useRequest(loadCapabilities).data?.capabilities ?? null;

  const canTune = useCan('sdr.control');
  const canSpectrum = useCan('spectrum.control');
  const tune = useCommand((hertz: number) => api.changeSdrSettings(device.id, { frequencyHz: hertz }));
  const reconfigure = useCommand((change: Partial<SpectrumConfig>) => api.changeSpectrum(device.id, change));
  const [frequency, setFrequency] = useState<number | null>(settings?.frequencyHz ?? null);
  const [seenFrequency, setSeenFrequency] = useState(settings?.frequencyHz ?? null);
  if ((settings?.frequencyHz ?? null) !== seenFrequency) {
    // The device was retuned (here, by a pipeline or by another client): the field follows it.
    setSeenFrequency(settings?.frequencyHz ?? null);
    setFrequency(settings?.frequencyHz ?? null);
  }

  const format = useCallback(
    (value: number, digits: number) =>
      formatNumber(value, { minimumFractionDigits: digits, maximumFractionDigits: digits }),
    [formatNumber],
  );
  const owner = device.availability.owner;
  const accepted = frequency !== null && (capabilities === null || acceptsFrequency(capabilities.frequencies, frequency));
  const nearFullScale = readout.peakDb !== null && readout.peakDb >= NEAR_FULL_SCALE_DB && !paused;
  const settingsFrequency = settings?.frequencyHz ?? null;
  const settingsRate = settings?.sampleRateSps ?? null;
  const fallbackWindow = useMemo(
    () =>
      settingsFrequency === null || settingsRate === null
        ? null
        : { startHz: settingsFrequency - settingsRate / 2, endHz: settingsFrequency + settingsRate / 2 },
    [settingsFrequency, settingsRate],
  );

  const spectrumWindow = useCallback(() => {
    const frame = frameRef.current;
    return frame === null ? fallbackWindow : frequencyWindow(frame.centerHz, frame.spanHz);
  }, [frameRef, fallbackWindow]);
  const markerLabel = (id: 'A' | 'B', hertz: number) =>
    t('spectrum.markers.markerLabel', { id, frequency: format(hertz / 1e6, 6) });
  const formatMarkerFrequency = (hertz: number) => t('spectrum.units.mhz', { value: format(hertz / 1e6, 4) });
  const stateText = paused ? t('spectrum.stream.paused') : t(STATE_KEYS[readout.state]);
  const refusal = readout.error === null ? null : i18n.has(`errors.${readout.error.code}`) ? t(`errors.${readout.error.code}` as never) : readout.error.message;
  const applyConfig = (change: Partial<SpectrumConfig>) => {
    void reconfigure.run(change).then((answer) => {
      if (answer !== null) setChanged(answer);
    });
  };

  return (
    <>
      <Card>
        <CardHeader
          title={t('spectrum.plot.title')}
          actions={
            <Button
              onClick={() => {
                setPaused((value) => !value);
              }}
            >
              <Icon icon={paused ? Play : Pause} />
              {paused ? t('spectrum.controls.resume') : t('spectrum.controls.pause')}
            </Button>
          }
        />
        <CardBody>
          <div className="spectrum-badges">
            {device.simulated && <Badge tone="attention">{t('spectrum.simulated')}</Badge>}
            {nearFullScale && (
              <Badge tone="error" role="status">
                {t('spectrum.clipping.badge')}
              </Badge>
            )}
            {spectrum?.config.averageMode === 'block' && (
              <Badge>{t('spectrum.average.badgeBlock', { count: formatNumber(spectrum.config.averageCount) })}</Badge>
            )}
            {spectrum?.config.averageMode === 'exponential' && (
              <Badge>{t('spectrum.average.badgeExponential', { value: formatNumber(spectrum.config.averageTimeConstantMs) })}</Badge>
            )}
            {paused && <Badge>{t('spectrum.stream.paused')}</Badge>}
          </div>
          <div className="spectrum-plot-wrap">
            <SpectrumCanvas
              frameRef={frameRef}
              scale={scale}
              peak={holdEnabled ? hold : null}
              fallbackWindow={fallbackWindow}
              label={t('spectrum.plot.label', { device: device.model ?? device.id })}
              frequencyUnit={t('spectrum.axis.frequencyUnit')}
              powerUnit={t('spectrum.axis.powerUnit')}
              formatNumber={format}
            />
            <MarkerOverlay
              markers={markers.markers}
              named={selected}
              getWindow={spectrumWindow}
              snap={markers.snap}
              onPlace={markers.place}
              onMove={markers.move}
              onStep={markers.step}
              onRemove={markers.remove}
              areaLabel={t('spectrum.markers.areaLabel')}
              markerLabel={markerLabel}
              formatFrequency={formatMarkerFrequency}
            />
          </div>
          <dl className="spectrum-readout">
            <div>
              <dt>{t('spectrum.readout.state')}</dt>
              <dd>{stateText}</dd>
            </div>
            <div>
              <dt>{t('spectrum.readout.center')}</dt>
              <dd>
                {t('spectrum.units.mhz', { value: format((readout.centerHz ?? settings?.frequencyHz ?? 0) / 1e6, 6) })}
              </dd>
            </div>
            <div>
              <dt>{t('spectrum.readout.span')}</dt>
              <dd>{t('spectrum.units.mhz', { value: format((readout.spanHz ?? settings?.sampleRateSps ?? 0) / 1e6, 3) })}</dd>
            </div>
            <div>
              <dt>{t('spectrum.readout.rate')}</dt>
              <dd>
                {readout.framesPerSecond === null ? t('spectrum.readout.none') : t('spectrum.units.fps', { value: format(readout.framesPerSecond, 1) })}
              </dd>
            </div>
            <div>
              <dt>{t('spectrum.readout.peak')}</dt>
              <dd className={nearFullScale ? 'spectrum-clip' : undefined}>
                {readout.peakDb === null ? t('spectrum.readout.none') : t('spectrum.units.dbfs', { value: format(readout.peakDb, 1) })}
              </dd>
            </div>
          </dl>
          {readout.state === 'refused' && refusal !== null && (
            <Alert tone="error" title={t('spectrum.stream.refusedTitle')}>
              {refusal}
            </Alert>
          )}
          {readout.state === 'stale' && !paused && <Alert tone="attention">{t('spectrum.stream.staleText')}</Alert>}
          {nearFullScale && (
            <Alert tone="attention" title={t('spectrum.clipping.title')}>
              {t('spectrum.clipping.text', { level: format(readout.peakDb, 1), threshold: format(NEAR_FULL_SCALE_DB, 0) })}
            </Alert>
          )}
        </CardBody>
      </Card>

      <WaterfallCard
        history={history}
        spectrumRate={publishedRate(spectrum)}
        paused={paused}
        fallbackWindow={fallbackWindow}
        deviceName={device.model ?? device.id}
        overlay={(getWindow) => (
          <MarkerOverlay
            markers={markers.markers}
            named={selected}
            getWindow={getWindow}
            snap={markers.snap}
            onPlace={markers.place}
            onMove={markers.move}
            onStep={markers.step}
            onRemove={markers.remove}
            areaLabel={t('spectrum.markers.areaLabel')}
            markerLabel={markerLabel}
            formatFrequency={formatMarkerFrequency}
          />
        )}
      />

      <MarkersCard
        controls={markers}
        frameRef={frameRef}
        named={selected}
        centerHz={readout.centerHz ?? settings?.frequencyHz ?? null}
      />

      {canSpectrum && (
        <AverageCard
          services={services}
          deviceId={device.id}
          spectrum={spectrum}
          onChanged={setChanged}
          noiseFloorDb={readout.noiseFloorDb}
        />
      )}

      <QualityCard
        services={services}
        deviceId={device.id}
        markers={markers.markers}
        profile={selected}
        quality={readout.quality}
        live={readout.state === 'live' && !paused}
      />

      <PeakHoldCard
        hold={hold}
        enabled={holdEnabled}
        onEnabledChange={(enabled) => {
          hold.start(enabled);
          setHoldEnabled(enabled);
        }}
      />

      {canTune && (
        <GainCard
          services={services}
          device={device}
          status={status}
          onStatus={onStatus}
          capabilities={capabilities}
          nearFullScale={nearFullScale}
        />
      )}

      <Card>
        <CardHeader title={t('spectrum.controls.title')} />
        <CardBody>
          <div className="spectrum-controls">
            {canTune && (
            <form
              onSubmit={(event) => {
                event.preventDefault();
                if (frequency !== null && accepted) {
                  void tune.run(frequency).then((answer) => {
                    if (answer !== null) onStatus(answer);
                  });
                }
              }}
            >
              <div className="spectrum-tune">
                <Field
                  label={t('spectrum.controls.center')}
                  help={owner === null ? undefined : t('spectrum.controls.ownedHelp', { pipeline: owner.pipeline })}
                  error={frequency !== null && !accepted ? t('spectrum.controls.outOfRange') : undefined}
                >
                  {(control) => (
                    <FrequencyInput
                      {...control}
                      value={frequency}
                      onChange={setFrequency}
                      unitLabel={t('spectrum.controls.unit')}
                      decimalSeparator={i18n.language === 'pt-BR' ? ',' : '.'}
                    />
                  )}
                </Field>
                <Button
                  type="submit"
                  variant="primary"
                  disabled={frequency === null || !accepted || tune.pending || owner !== null}
                >
                  {t('spectrum.controls.tune')}
                </Button>
              </div>
            </form>
            )}
            {tune.error !== null && (
              <Alert tone="error" title={t('spectrum.controls.tuneRefused')}>
                {presentApiError(tune.error, i18n).message}
              </Alert>
            )}

            {canSpectrum && spectrum !== null && (
              <div className="form-grid">
                <Field label={t('spectrum.controls.fftSize')} help={t('spectrum.controls.fftHelp')}>
                  {(control) => (
                    <Select
                      {...control}
                      value={spectrum.config.fftSize}
                      disabled={reconfigure.pending}
                      onChange={(event) => {
                        applyConfig({ fftSize: Number(event.target.value) });
                      }}
                    >
                      {withCurrent(fftSizes(spectrum.limits.fftSizeMin, spectrum.limits.fftSizeMax), spectrum.config.fftSize).map((size) => (
                        <option key={size} value={size}>
                          {formatNumber(size)}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
                <Field label={t('spectrum.controls.window')}>
                  {(control) => (
                    <Select
                      {...control}
                      value={spectrum.config.window}
                      disabled={reconfigure.pending}
                      onChange={(event) => {
                        applyConfig({ window: event.target.value });
                      }}
                    >
                      {spectrum.limits.windows.map((name) => (
                        <option key={name} value={name}>
                          {name}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
                <Field label={t('spectrum.controls.rate')} help={t('spectrum.controls.rateHelp')}>
                  {(control) => (
                    <Select
                      {...control}
                      value={spectrum.config.framesPerSecond}
                      disabled={reconfigure.pending}
                      onChange={(event) => {
                        applyConfig({ framesPerSecond: Number(event.target.value) });
                      }}
                    >
                      {withCurrent(
                        RATE_CHOICES.filter((rate) => rate <= spectrum.limits.maxFramesPerSecond),
                        spectrum.config.framesPerSecond,
                      ).map((rate) => (
                        <option key={rate} value={rate}>
                          {t('spectrum.units.fps', { value: formatNumber(rate) })}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
              </div>
            )}
            {reconfigure.error !== null && (
              <Alert tone="error" title={t('spectrum.controls.fftRefused')}>
                {presentApiError(reconfigure.error, i18n).message}
              </Alert>
            )}
            {info.status === 'error' && spectrum === null && (
              <Alert tone="error">{presentApiError(info.error, i18n).message}</Alert>
            )}

            <div className="form-grid">
              <Field label={t('spectrum.controls.reference')} help={t('spectrum.controls.referenceHelp')}>
                {(control) => (
                  <Select
                    {...control}
                    value={scale.referenceDb}
                    onChange={(event) => {
                      setScale({ ...scale, referenceDb: Number(event.target.value) });
                    }}
                  >
                    {withCurrent(REFERENCE_CHOICES, scale.referenceDb)
                      .sort((a, b) => b - a)
                      .map((level) => (
                        <option key={level} value={level}>
                          {t('spectrum.units.dbfs', { value: formatNumber(level) })}
                        </option>
                      ))}
                  </Select>
                )}
              </Field>
              <Field label={t('spectrum.controls.range')}>
                {(control) => (
                  <Select
                    {...control}
                    value={scale.rangeDb}
                    onChange={(event) => {
                      setScale({ ...scale, rangeDb: Number(event.target.value) });
                    }}
                  >
                    {withCurrent(RANGE_CHOICES, scale.rangeDb).map((range) => (
                      <option key={range} value={range}>
                        {t('spectrum.units.db', { value: formatNumber(range) })}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
            </div>
            <p className="spectrum-note">{t('spectrum.controls.sharedNote')}</p>
          </div>
        </CardBody>
      </Card>
    </>
  );
}
