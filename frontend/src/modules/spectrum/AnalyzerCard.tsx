// SPDX-License-Identifier: GPL-3.0-or-later

import { Lock, Maximize2, Pause, Play, Radio, SlidersHorizontal } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { presentApiError } from '../../api/present';
import type { SpectrumFrame } from '../../api/spectrumFrame';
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
import { PlotView, viewWindow } from '../../components/plotView';
import { Select } from '../../components/Select';
import { SpectrumCanvas } from '../../components/SpectrumCanvas';
import { frequencyWindow, MARGINS, NEAR_FULL_SCALE_DB, type FrequencyWindow } from '../../components/spectrumPlot';
import { WaterfallCanvas } from '../../components/WaterfallCanvas';
import { NO_ZOOM, WaterfallHistory, ZOOM_CHOICES, type FrequencyZoom } from '../../components/waterfallPlot';
import { useI18n } from '../../i18n/useI18n';
import { usePipelines } from '../pipeline-manager/usePipelines';
import { DisplayDialog } from './DisplayDialog';
import { autoScale, useDisplaySettings, waterfallLevels } from './displaySettings';
import { acceptsFrequency } from './firstConfig';
import { MarkerOverlay, type DragPhase } from './MarkerOverlay';
import { MarkersCard, useMarkers } from './MarkersCard';
import { profileMarkersOf, runningReceptionOf, type NamedMarker } from './markers';
import { PeakHold } from './peakHold';
import { QualityCard } from './QualityCard';
import { ReceiverDialog } from './ReceiverDialog';
import type { SpectrumServices } from './services';
import { useCommand } from './useCommand';
import { useSpectrumStream, type StreamState } from './useSpectrumStream';

/** A drag retunes to a whole multiple of this, hertz. */
const TUNE_STEP_HZ = 1000;
/** How long the plots stay moved by a drag while the receiver retunes, at most, milliseconds. */
const PAN_HOLD_MS = 3000;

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
  /** Overrides the markers of the selected satellite profile (tests); by default they come from the running reception or the Satellite Manager selection. */
  readonly profileMarkers?: readonly NamedMarker[];
}

/**
 * The live spectrum and waterfall of a connected, configured device, drawn like a desktop SDR receiver: one panel with
 * the smoothed trace above the scrolling waterfall, a toolbar, and the options in two dialogs (display and receiver).
 * While a reception uses the receiver its frequency is locked; otherwise dragging the plot retunes it.
 */
export function AnalyzerCard({ services, device, status, onStatus, profileMarkers }: AnalyzerCardProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const { api, socket } = services;
  const settings = status.settings;

  const [display, changeDisplay] = useDisplaySettings();
  const [paused, setPaused] = useState(false);
  const [displayOpen, setDisplayOpen] = useState(false);
  const [receiverOpen, setReceiverOpen] = useState(false);
  // The one subscription of the connection feeds the spectrum (latest frame) and the waterfall (every frame).
  const [history] = useState(() => new WaterfallHistory());
  const [hold] = useState(() => new PeakHold());
  const [view] = useState(() => new PlotView());
  const [zoom, setZoom] = useState<FrequencyZoom>(NO_ZOOM);
  const [holdEnabled, setHoldEnabled] = useState(false);
  // The frequency a drag retuned to: the plots stay moved until a frame of that center arrives.
  const pendingCenter = useRef<number | null>(null);
  // The first live frame fits the scale when the operator never chose one.
  const fitPending = useRef(!display.scaleChosen);
  const [fitFrame, setFitFrame] = useState<SpectrumFrame | null>(null);
  const { frameRef, readout } = useSpectrumStream(socket, device.id, !paused, undefined, (frame) => {
    history.push(frame);
    if (hold.collecting) hold.update(frame);
    if (pendingCenter.current !== null && Math.abs(frame.centerHz - pendingCenter.current) < 1) {
      pendingCenter.current = null;
      view.setPan(0);
    }
    if (fitPending.current) {
      fitPending.current = false;
      setFitFrame(frame);
    }
  });
  useEffect(() => {
    history.setRowsPerSecond(display.rowsPerSecond);
  }, [history, display.rowsPerSecond]);
  useEffect(() => {
    view.setZoom(zoom);
  }, [view, zoom]);
  useEffect(() => {
    if (fitFrame === null) return;
    const fit = autoScale(fitFrame);
    changeDisplay({ scale: fit.scale, levels: fit.levels });
  }, [fitFrame, changeDisplay]);

  const markers = useMarkers(frameRef);
  // The reception that reads the receiver gives the satellite; otherwise the Satellite Manager selection does.
  const loadSatellites = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const satellites = useRequest(loadSatellites).data;
  const pipelines = usePipelines({ api, socket });
  const pipelineList = pipelines.status === 'ready' ? pipelines.list : null;
  const owner = device.availability.owner;
  const ownerName = owner?.pipeline ?? null;
  const reception = useMemo(
    () => runningReceptionOf(pipelineList, satellites, device.id, ownerName),
    [pipelineList, satellites, device.id, ownerName],
  );
  const selected = useMemo(() => {
    if (profileMarkers !== undefined) return profileMarkers;
    return reception !== null && reception.markers.length > 0 ? reception.markers : profileMarkersOf(satellites);
  }, [profileMarkers, reception, satellites]);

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
  const tunable = canTune && owner === null;
  const tune = useCommand((hertz: number) => api.changeSdrSettings(device.id, { frequencyHz: hertz }));
  const reconfigure = useCommand((change: Partial<SpectrumConfig>) => api.changeSpectrum(device.id, change));
  const [frequency, setFrequency] = useState<number | null>(settings?.frequencyHz ?? null);
  const [seenFrequency, setSeenFrequency] = useState(settings?.frequencyHz ?? null);
  if ((settings?.frequencyHz ?? null) !== seenFrequency) {
    // The device was retuned (here, by a pipeline or by another client): the field follows it.
    setSeenFrequency(settings?.frequencyHz ?? null);
    setFrequency(settings?.frequencyHz ?? null);
  }
  const accepts = useCallback(
    (hertz: number) => capabilities === null || acceptsFrequency(capabilities.frequencies, hertz),
    [capabilities],
  );
  const accepted = frequency !== null && accepts(frequency);

  const format = useCallback(
    (value: number, digits: number) =>
      formatNumber(value, { minimumFractionDigits: digits, maximumFractionDigits: digits }),
    [formatNumber],
  );
  const formatClock = useMemo(() => {
    const clock = new Intl.DateTimeFormat(i18n.language, { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' });
    return (micros: number) => clock.format(new Date(micros / 1000));
  }, [i18n.language]);
  const nearFullScale = readout.peakDb !== null && readout.peakDb >= NEAR_FULL_SCALE_DB && !paused;
  const settingsFrequency = settings?.frequencyHz ?? null;
  const settingsRate = settings?.sampleRateSps ?? null;
  const fallbackWindow = useMemo<FrequencyWindow | null>(
    () =>
      settingsFrequency === null || settingsRate === null
        ? null
        : { startHz: settingsFrequency - settingsRate / 2, endHz: settingsFrequency + settingsRate / 2 },
    [settingsFrequency, settingsRate],
  );
  const fullWindow = useCallback((): FrequencyWindow | null => {
    const frame = frameRef.current;
    return frame === null ? fallbackWindow : frequencyWindow(frame.centerHz, frame.spanHz);
  }, [frameRef, fallbackWindow]);
  const shownWindow = useCallback(() => viewWindow(fullWindow(), view), [fullWindow, view]);
  const currentCenter = () => frameRef.current?.centerHz ?? settingsFrequency;

  const retune = (hertz: number) => {
    const target = Math.round(hertz / TUNE_STEP_HZ) * TUNE_STEP_HZ;
    if (!accepts(target)) {
      view.setPan(0);
      return;
    }
    pendingCenter.current = target;
    setTimeout(() => {
      if (pendingCenter.current === target) {
        pendingCenter.current = null;
        view.setPan(0);
      }
    }, PAN_HOLD_MS);
    void tune.run(target).then((answer) => {
      if (answer === null) {
        pendingCenter.current = null;
        view.setPan(0);
      } else {
        onStatus(answer);
      }
    });
  };

  // Dragging the plot: with the receiver free it retunes (the plots follow the pointer until the receiver answers);
  // with a zoom it moves the zoomed view.
  const dragStart = useRef<{ center: number | null; position: number } | null>(null);
  const onDrag = (deltaHz: number, phase: DragPhase) => {
    dragStart.current ??= { center: currentCenter(), position: zoom.position };
    const start = dragStart.current;
    if (phase !== 'move') dragStart.current = null;
    if (tunable && start.center !== null) {
      if (phase === 'cancel') view.setPan(0);
      else view.setPan(-deltaHz);
      if (phase === 'end') retune(start.center - deltaHz);
      return;
    }
    const full = fullWindow();
    if (full === null || zoom.factor <= 1) return;
    const free = (full.endHz - full.startHz) * (1 - 1 / zoom.factor);
    const position = phase === 'cancel' ? start.position : Math.min(1, Math.max(0, start.position - deltaHz / free));
    view.setZoom({ factor: zoom.factor, position });
    if (phase !== 'move') setZoom({ factor: zoom.factor, position });
  };
  const draggable = tunable || zoom.factor > 1;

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
  const centerHz = readout.centerHz ?? settingsFrequency;
  const overlay = (
    <MarkerOverlay
      markers={markers.markers}
      named={selected}
      getWindow={shownWindow}
      snap={markers.snap}
      onPlace={markers.place}
      onMove={markers.move}
      onStep={markers.step}
      onRemove={markers.remove}
      onDrag={draggable ? onDrag : undefined}
      draggable={draggable}
      areaLabel={tunable ? t('spectrum.view.areaTunable') : t('spectrum.markers.areaLabel')}
      markerLabel={markerLabel}
      formatFrequency={formatMarkerFrequency}
    />
  );

  return (
    <>
      <Card className="spectrum-panel">
        <CardHeader
          title={t('spectrum.view.title')}
          actions={
            <>
              <Button
                onClick={() => {
                  setPaused((value) => !value);
                }}
              >
                <Icon icon={paused ? Play : Pause} />
                {paused ? t('spectrum.controls.resume') : t('spectrum.controls.pause')}
              </Button>
              <Button
                disabled={readout.peakDb === null}
                onClick={() => {
                  const frame = frameRef.current;
                  if (frame === null) return;
                  const fit = autoScale(frame);
                  changeDisplay({ scale: fit.scale, levels: fit.levels, scaleChosen: true });
                }}
              >
                <Icon icon={Maximize2} />
                {t('spectrum.view.autoScale')}
              </Button>
              <Button
                onClick={() => {
                  setDisplayOpen(true);
                }}
              >
                <Icon icon={SlidersHorizontal} />
                {t('spectrum.view.display')}
              </Button>
              {canTune && (
                <Button
                  onClick={() => {
                    setReceiverOpen(true);
                  }}
                >
                  <Icon icon={Radio} />
                  {t('spectrum.view.receiver')}
                </Button>
              )}
            </>
          }
        />
        <CardBody>
          <div className="spectrum-toolbar">
            <div className="spectrum-frequency">
              {tunable ? (
                <form
                  className="spectrum-tune-inline"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (frequency !== null && accepted) {
                      void tune.run(frequency).then((answer) => {
                        if (answer !== null) onStatus(answer);
                      });
                    }
                  }}
                >
                  <Field
                    label={t('spectrum.controls.center')}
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
                  <Button type="submit" variant="primary" disabled={frequency === null || !accepted || tune.pending}>
                    {t('spectrum.controls.tune')}
                  </Button>
                </form>
              ) : (
                <div className="spectrum-frequency-readout">
                  <span className="spectrum-frequency-label">{t('spectrum.controls.center')}</span>
                  <span className="spectrum-frequency-value">
                    {centerHz === null ? t('spectrum.readout.none') : t('spectrum.units.mhz', { value: format(centerHz / 1e6, 6) })}
                  </span>
                </div>
              )}
            </div>
            <Field label={t('spectrum.waterfall.zoom')}>
              {(control) => (
                <Select
                  {...control}
                  value={zoom.factor}
                  onChange={(event) => {
                    setZoom({ ...zoom, factor: Number(event.target.value) });
                  }}
                >
                  {ZOOM_CHOICES.map((factor) => (
                    <option key={factor} value={factor}>
                      {t('spectrum.waterfall.zoomFactor', { factor: formatNumber(factor) })}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            {zoom.factor > 1 && (
              <Field label={t('spectrum.waterfall.position')}>
                {(control) => (
                  <input
                    {...control}
                    className="waterfall-pan"
                    type="range"
                    min={0}
                    max={1}
                    step={0.01}
                    value={zoom.position}
                    onChange={(event) => {
                      setZoom({ ...zoom, position: Number(event.target.value) });
                    }}
                  />
                )}
              </Field>
            )}
          </div>
          <div className="spectrum-badges">
            {owner !== null && (
              <Badge tone="info">
                <Icon icon={Lock} />
                {reception?.satellite == null
                  ? t('spectrum.view.reception', { pipeline: owner.pipeline })
                  : t('spectrum.view.receptionSatellite', { pipeline: owner.pipeline, satellite: reception.satellite })}
              </Badge>
            )}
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
          {owner !== null && (
            <p className="spectrum-note">
              {(owner.liveSettings ?? []).includes('gain')
                ? t('spectrum.view.lockedGain', { pipeline: owner.pipeline })
                : t('spectrum.view.locked', { pipeline: owner.pipeline })}
            </p>
          )}
          <div className="spectrum-stack">
            <div className="spectrum-plot-wrap">
              <SpectrumCanvas
                frameRef={frameRef}
                scale={display.scale}
                smoothing={display.smoothing}
                palette={display.palette}
                customColors={display.customColors}
                fill={display.fill}
                view={view}
                peak={holdEnabled ? hold : null}
                fallbackWindow={fallbackWindow}
                label={t('spectrum.plot.label', { device: device.model ?? device.id })}
                frequencyUnit={t('spectrum.axis.frequencyUnit')}
                powerUnit={t('spectrum.axis.powerUnit')}
                formatNumber={format}
                onScaleChange={(scale) => {
                  changeDisplay({ scale, scaleChosen: true });
                }}
                scaleLabel={t('spectrum.view.levelAxis')}
                scaleValueText={t('spectrum.view.levelAxisValue', {
                  reference: formatNumber(display.scale.referenceDb),
                  range: formatNumber(display.scale.rangeDb),
                })}
              />
              {overlay}
              {tunable && (
                <div
                  className="spectrum-frequency-strip"
                  style={{ left: MARGINS.left, right: MARGINS.right, height: MARGINS.bottom }}
                  title={t('spectrum.view.frequencyStrip')}
                  aria-hidden="true"
                  data-testid="frequency-strip"
                  onClick={(event) => {
                    const window = shownWindow();
                    const box = event.currentTarget.getBoundingClientRect();
                    if (window === null || box.width <= 0) return;
                    const fraction = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
                    retune(window.startHz + fraction * (window.endHz - window.startHz));
                  }}
                />
              )}
            </div>
            <WaterfallCanvas
              history={history}
              colorMap={display.colorMap}
              range={waterfallLevels(display)}
              lineHeight={display.lineHeight}
              view={view}
              palette={display.palette}
              customColors={display.customColors}
              fallbackWindow={fallbackWindow}
              label={t('spectrum.waterfall.label', { device: device.model ?? device.id })}
              frequencyUnit={t('spectrum.axis.frequencyUnit')}
              formatNumber={format}
              formatClock={formatClock}
            >
              {overlay}
            </WaterfallCanvas>
          </div>
          {tunable && <p className="spectrum-note">{t('spectrum.view.tuneHelp')}</p>}
          <dl className="spectrum-readout">
            <div>
              <dt>{t('spectrum.readout.state')}</dt>
              <dd>{stateText}</dd>
            </div>
            <div>
              <dt>{t('spectrum.readout.center')}</dt>
              <dd>{t('spectrum.units.mhz', { value: format((centerHz ?? 0) / 1e6, 6) })}</dd>
            </div>
            <div>
              <dt>{t('spectrum.readout.span')}</dt>
              <dd>{t('spectrum.units.mhz', { value: format((readout.spanHz ?? settingsRate ?? 0) / 1e6, 3) })}</dd>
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
            <div>
              <dt>{t('spectrum.readout.noise')}</dt>
              <dd>
                {readout.noiseFloorDb === null ? t('spectrum.readout.none') : t('spectrum.units.dbfs', { value: format(readout.noiseFloorDb, 1) })}
              </dd>
            </div>
          </dl>
          {tune.error !== null && (
            <Alert tone="error" title={t('spectrum.controls.tuneRefused')}>
              {presentApiError(tune.error, i18n).message}
            </Alert>
          )}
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
          {info.status === 'error' && spectrum === null && <Alert tone="error">{presentApiError(info.error, i18n).message}</Alert>}
        </CardBody>
      </Card>

      <MarkersCard controls={markers} frameRef={frameRef} named={selected} centerHz={centerHz} />

      <QualityCard
        services={services}
        deviceId={device.id}
        markers={markers.markers}
        profile={selected}
        quality={readout.quality}
        live={readout.state === 'live' && !paused}
      />

      <DisplayDialog
        open={displayOpen}
        onClose={() => {
          setDisplayOpen(false);
        }}
        settings={display}
        onChange={changeDisplay}
        history={history}
        spectrum={spectrum}
        canSpectrum={canSpectrum}
        reconfigure={reconfigure}
        onSpectrumChange={applyConfig}
        onSpectrumChanged={setChanged}
        services={services}
        deviceId={device.id}
        noiseFloorDb={readout.noiseFloorDb}
        hold={hold}
        holdEnabled={holdEnabled}
        onHoldEnabledChange={(enabled) => {
          hold.start(enabled);
          setHoldEnabled(enabled);
        }}
      />
      {canTune && (
        <ReceiverDialog
          open={receiverOpen}
          onClose={() => {
            setReceiverOpen(false);
          }}
          services={services}
          device={device}
          status={status}
          onStatus={onStatus}
          capabilities={capabilities}
          nearFullScale={nearFullScale}
          tune={tune}
        />
      )}
    </>
  );
}
