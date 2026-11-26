// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp, Minus, Smartphone, Volume2 } from 'lucide-react';
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { api, socket } from '../../api';
import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { SocketClient } from '../../api/socket';
import type { AlignmentSignal, SdrDevice, SatelliteList, StandardStateName } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can, useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge, type Tone } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { StateBadge } from '../../components/StateBadge';
import { Switch } from '../../components/Switch';
import type { ChartSeries } from '../../components/TimeSeriesChart';
import { MISSING_VALUE } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { usePipelines } from '../pipeline-manager/usePipelines';
import { DeviceStateBadge, deviceTitle } from '../sdr/SdrDeviceList';
import { useSdrDevices } from '../sdr/useSdrDevices';
import { allProfileMarkers } from '../spectrum/markers';
import { DEFAULT_BAND_WIDTH_HZ, bandAround, parseNumber, widthAccepted } from '../spectrum/quality';
import { useCommand } from '../spectrum/useCommand';
import { AlignmentLog } from './AlignmentLog';
import { browserTonePlayer, type TonePlayer, type TonePlayerFactory } from './alignmentTone';
import { FieldSignal, FieldSignalWaiting, ReceiverPanel, type FieldDevice } from './FieldSignal';
import { runningBandOf } from './runningBand';
import { bestOf, toneFor, trendOf, type Trend } from './signal';
import { useAlignmentSignal } from './useAlignmentSignal';

const TimeSeriesChart = lazy(() =>
  import('../../components/TimeSeriesChart').then((module) => ({ default: module.TimeSeriesChart })),
);

/** What the signal page needs from the application. */
export interface SignalServices {
  readonly api: Pick<
    ApiClient,
    | 'getSdrDevices'
    | 'rescanSdrDevices'
    | 'getSdrCapabilities'
    | 'probeSdrDevice'
    | 'getSatellites'
    | 'getPipelines'
    | 'getSignalQuality'
    | 'setQualityBand'
    | 'clearQualityBand'
    | 'getAlignmentSignal'
    | 'getAlignmentLog'
    | 'recordAlignment'
    | 'deleteAlignmentEntry'
    | 'getSdrDeviceStatus'
    | 'changeSdrSettings'
  >;
  readonly socket: Pick<SocketClient, 'subscribe' | 'subscribeSpectrum'>;
}

const APPLICATION_SERVICES: SignalServices = { api, socket };

const LEVEL_TONES: Record<string, Tone | undefined> = { none: undefined, weak: 'attention', usable: 'info', good: 'success' };

/** The standard state shown for a spectrum estimate that has no value (task 271), with the reason beside it. */
const SPECTRUM_STATES: Readonly<Record<Exclude<AlignmentSignal['spectrum']['state'], 'measuring'>, Exclude<StandardStateName, 'Warning' | 'Error'>>> = {
  waiting: 'Initializing',
  noBand: 'Stopped',
  noDevice: 'Stopped',
  notImplemented: 'Not Implemented',
};

const TREND_ICONS = { rising: ArrowUp, falling: ArrowDown, steady: Minus, unknown: Minus } as const;

function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

/** The SNR is the one value the big readout and the tone follow. */
function snrOf(signal: AlignmentSignal | null): number | null {
  return signal?.spectrum.state === 'measuring' ? signal.spectrum.snrDb : null;
}

interface SignalPageProps {
  readonly services?: SignalServices;
  /** Makes the audio player; `null` when the browser has none (tests give their own). */
  readonly tone?: TonePlayerFactory;
  /** Opens in the field mode (task 260). */
  readonly initialField?: boolean;
  /** Leaves the alignment log out: the alignment assistant (task 115) shows it in its own step. */
  readonly hideLog?: boolean;
  /** The wake lock and vibration of the field mode (tests give their own). */
  readonly fieldDevice?: FieldDevice;
  /** Switches from the Signal mode of the full-screen view to its Point mode (task 335); the Point button does nothing without it. */
  readonly onOpenPoint?: (() => void) | undefined;
}

/**
 * The alignment signal (task 114): a large readout of the signal the receiver sees while the
 * antenna is moved, with its trend, the best value of this session, the last minute as a chart and
 * the alignment log. Each value says where it comes from: the spectrum estimate is calculated from
 * the spectrum of the receiver, the decoder values are estimates and counters of a running
 * pipeline; a source that has nothing says so, and nothing is shown for it. The page reads the
 * signal only while it is open.
 */
export function SignalPage({ services = APPLICATION_SERVICES, tone = browserTonePlayer, initialField = false, hideLog = false, fieldDevice, onOpenPoint }: SignalPageProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const devices = useSdrDevices(services);
  const [chosen, setChosen] = useState<string | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);
  const [field, setField] = useState(initialField);

  const list = devices.status === 'ready' ? devices.list.devices.filter((device) => device.detected) : [];
  const device = list.find((entry) => entry.id === chosen) ?? list.find(isOpen) ?? list[0] ?? null;
  const deviceId = device !== null && isOpen(device) ? device.id : null;
  const state = useAlignmentSignal(services, deviceId, refreshKey);
  const { signal, history } = state;

  const snr = snrOf(signal);
  const trend: Trend = trendOf(history.map((sample) => sample.snrDb));
  // The best value of this session: reset by the operator, and when the device changes.
  const [bestFrom, setBestFrom] = useState(0);
  const best = bestOf(history.filter((sample) => sample.time > bestFrom).map((sample) => sample.snrDb));

  const [sound, setSound] = useState(false);
  const player = useRef<TonePlayer | null>(null);
  const [soundUnavailable, setSoundUnavailable] = useState(false);
  // The player is made by the switch itself: a browser lets a page play sound only after the person asked for it.
  const switchSound = (on: boolean) => {
    setSoundUnavailable(false);
    player.current?.stop();
    player.current = null;
    if (!on) {
      setSound(false);
      return;
    }
    const made = tone();
    if (made === null) {
      setSoundUnavailable(true);
      setSound(false);
      return;
    }
    player.current = made;
    setSound(true);
  };
  useEffect(
    () => () => {
      player.current?.stop();
      player.current = null;
    },
    [],
  );
  useEffect(() => {
    player.current?.setPitch(toneFor(snr));
  }, [snr, sound]);

  const header = <p className="alignment-note">{t('antennaAlignment.signal.intro')}</p>;
  // The full-screen view is on screen from the first render, so that a change of mode keeps the full screen and the history entry.
  const leaveField = () => {
    setField(false);
  };
  if (field && devices.status !== 'ready') {
    return (
      <FieldSignalWaiting
        {...(devices.status === 'error' ? { error: devices.error, onRetry: devices.reload } : {})}
        onExit={leaveField}
        onPoint={onOpenPoint}
        {...(fieldDevice === undefined ? {} : { browser: fieldDevice })}
      />
    );
  }
  if (devices.status === 'loading') return <LoadingIndicator />;
  if (devices.status === 'error') return <ErrorBlock error={devices.error} onRetry={devices.reload} />;

  if (field) {
    return (
      <FieldSignal
        services={services}
        device={device}
        signal={signal}
        synchronized={state.decoderSynchronized}
        failed={state.failed}
        tone={tone}
        onExit={() => {
          setField(false);
        }}
        onPoint={onOpenPoint}
        {...(fieldDevice === undefined ? {} : { browser: fieldDevice })}
      />
    );
  }

  return (
    <div className="alignment-signal">
      {header}
      <div className="alignment-actions">
        <Button
          variant="primary"
          onClick={() => {
            // The tone of the full page stops: the field mode has its own, off by default.
            switchSound(false);
            setField(true);
          }}
        >
          <Icon icon={Smartphone} />
          {t('antennaAlignment.field.open')}
        </Button>
      </div>
      {list.length === 0 || device === null ? (
        <Card>
          <CardBody>
            <EmptyState icon={Volume2} title={t('antennaAlignment.signal.noDeviceTitle')}>
              {t('antennaAlignment.signal.noDevice')}
            </EmptyState>
          </CardBody>
        </Card>
      ) : (
        <>
          <Card>
            <CardHeader title={t('antennaAlignment.signal.sourceTitle')} />
            <CardBody>
              <div className="alignment-source">
                <Field label={t('antennaAlignment.signal.device')}>
                  {(control) => (
                    <Select
                      {...control}
                      value={device.id}
                      onChange={(event) => {
                        setChosen(event.target.value);
                        setBestFrom(Date.now());
                      }}
                    >
                      {list.map((entry) => (
                        <option key={entry.id} value={entry.id}>
                          {deviceTitle(entry, t('sdr.card.unknownModel'))}
                          {entry.serial === null ? '' : ` (${entry.serial})`}
                          {entry.simulated ? ` - ${t('sdr.card.simulated')}` : ''}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
                <DeviceStateBadge device={device} />
              </div>
              {deviceId === null ? (
                <Alert tone="attention" title={t('antennaAlignment.signal.notConnectedTitle')}>
                  {t('antennaAlignment.signal.notConnected')}
                </Alert>
              ) : (
                <BandCard services={services} deviceId={deviceId} onChanged={() => {
                  setRefreshKey((key) => key + 1);
                }} />
              )}
            </CardBody>
          </Card>

          <Card>
            <CardHeader title={t('antennaAlignment.signal.readoutTitle')} />
            <CardBody>
              <Readout
                signal={signal}
                trend={trend}
                best={best}
                synchronized={state.decoderSynchronized}
                failed={state.failed}
                onResetBest={() => {
                  setBestFrom(Date.now());
                }}
              />
              <div className="alignment-sound">
                <Switch
                  label={t('antennaAlignment.signal.sound')}
                  help={t('antennaAlignment.signal.soundHelp')}
                  checked={sound}
                  onChange={(event) => {
                    switchSound(event.target.checked);
                  }}
                />
                {soundUnavailable && (
                  <Alert tone="attention">{t('antennaAlignment.signal.soundUnavailable')}</Alert>
                )}
              </div>
            </CardBody>
          </Card>

          <HistoryCard history={history} />

          {deviceId !== null && (
            <Card>
              <CardHeader title={t('antennaAlignment.signal.receiverTitle')} />
              <CardBody>
                <Can permission="sdr.control">
                  <ReceiverPanel key={device.id} services={services} device={device} />
                </Can>
              </CardBody>
            </Card>
          )}
        </>
      )}
      {!hideLog && <AlignmentLog services={services} device={deviceId} />}
      <p className="alignment-note">
        {signal === null ? '' : t('antennaAlignment.signal.rate', { ms: formatNumber(signal.minIntervalMs) })}
      </p>
    </div>
  );
}

function trendLabel(trend: Trend, t: ReturnType<typeof useI18n>['t']): string {
  return t(`antennaAlignment.signal.trend.${trend}`);
}

interface ReadoutProps {
  readonly signal: AlignmentSignal | null;
  readonly trend: Trend;
  readonly best: number | null;
  readonly synchronized: boolean | null;
  readonly failed: boolean;
  readonly onResetBest: () => void;
}

/** The big values: the SNR with its level, trend and best; the decoder next to it; each with its source. */
function Readout({ signal, trend, best, synchronized, failed, onResetBest }: ReadoutProps) {
  const { t, formatNumber } = useI18n();
  if (signal === null) return failed ? <Alert tone="error">{t('antennaAlignment.signal.failed')}</Alert> : <LoadingIndicator />;
  const { spectrum, decoder } = signal;
  const measuring = spectrum.state === 'measuring';
  const decimal = (value: number | null, unit: string) =>
    value === null ? MISSING_VALUE : `${formatNumber(value, { maximumFractionDigits: 1 })} ${unit}`;
  return (
    <div className="alignment-readout">
      {failed && <Alert tone="attention">{t('antennaAlignment.signal.failed')}</Alert>}
      <section className="alignment-source-block" aria-labelledby="alignment-spectrum-title">
        <h3 id="alignment-spectrum-title" className="alignment-heading">
          {t('antennaAlignment.signal.spectrumSource')}
          <Badge dot={false} tone="attention">
            {t('antennaAlignment.signal.calculated')}
          </Badge>
        </h3>
        <div className="alignment-big" aria-live="off">
          <span className="alignment-big-value" data-testid="alignment-snr">
            {measuring ? decimal(spectrum.snrDb, 'dB') : MISSING_VALUE}
          </span>
          {measuring && spectrum.level !== null && (
            <Badge tone={LEVEL_TONES[spectrum.level]}>{t(`spectrum.quality.levels.${spectrum.level}`)}</Badge>
          )}
        </div>
        {spectrum.state !== 'measuring' && (
          <p className="alignment-note">
            <StateBadge state={SPECTRUM_STATES[spectrum.state]} /> {t(`antennaAlignment.signal.spectrumState.${spectrum.state}`)}
          </p>
        )}
        {measuring && (
          <ul className="alignment-facts">
            <li>
              <Icon icon={TREND_ICONS[trend]} />
              {t('antennaAlignment.signal.trendLabel', { trend: trendLabel(trend, t) })}
            </li>
            <li>
              {t('antennaAlignment.signal.best', { value: decimal(best, 'dB') })}
              <Button variant="secondary" onClick={onResetBest}>
                {t('antennaAlignment.signal.resetBest')}
              </Button>
            </li>
            <li>{t('antennaAlignment.signal.power', { value: decimal(spectrum.channelPowerDbfs, 'dBFS') })}</li>
          </ul>
        )}
      </section>

      <section className="alignment-source-block" aria-labelledby="alignment-decoder-title">
        <h3 id="alignment-decoder-title" className="alignment-heading">
          {t('antennaAlignment.signal.decoderSource')}
          <Badge dot={false} tone="attention">
            {t('antennaAlignment.signal.estimate')}
          </Badge>
        </h3>
        {decoder.state === 'unavailable' ? (
          <p className="alignment-note">{t('antennaAlignment.signal.decoderUnavailable')}</p>
        ) : (
          <ul className="alignment-facts">
            <li>
              {t('antennaAlignment.signal.synchronization', {
                state:
                  synchronized === null
                    ? t('antennaAlignment.signal.syncUnknown')
                    : synchronized
                      ? t('antennaAlignment.signal.synchronized')
                      : t('antennaAlignment.signal.notSynchronized'),
              })}
            </li>
            <li>{t('antennaAlignment.signal.errorRate', { value: decimal(decoder.channelErrorRatePercent.value, '%') })}</li>
            <li>{t('antennaAlignment.signal.inputLevel', { value: decimal(decoder.signalLevelDbfs.value, 'dBFS') })}</li>
          </ul>
        )}
      </section>
    </div>
  );
}

/** The last readings of the SNR as a chart. */
function HistoryCard({ history }: { readonly history: ReturnType<typeof useAlignmentSignal>['history'] }) {
  const { t } = useI18n();
  const series: readonly ChartSeries[] = useMemo(
    () => [{ name: 'snr', label: t('antennaAlignment.signal.chartSnr'), unit: 'dB', color: '--acc-info', kind: 'line' }],
    [t],
  );
  const data = useMemo(
    () => [history.map((sample) => sample.time / 1000), history.map((sample) => sample.snrDb)],
    [history],
  );
  const any = history.some((sample) => sample.snrDb !== null);
  return (
    <Card>
      <CardHeader title={t('antennaAlignment.signal.historyTitle')} />
      <CardBody>
        {any ? (
          <Suspense fallback={<LoadingIndicator />}>
            <TimeSeriesChart series={series} data={data} label={t('antennaAlignment.signal.historyTitle')} />
          </Suspense>
        ) : (
          <p className="alignment-note">{t('antennaAlignment.signal.historyEmpty')}</p>
        )}
      </CardBody>
    </Card>
  );
}

/**
 * The band the spectrum estimate measures: the downlink of the selected satellite profile, or a
 * frequency typed in megahertz, with a width in kilohertz. The server measures only a band that was
 * selected, so without one the estimate says so instead of showing a value.
 */
function BandCard({
  services,
  deviceId,
  onChanged,
}: {
  readonly services: SignalServices;
  readonly deviceId: string;
  readonly onChanged: () => void;
}) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const { api: client } = services;
  const loadBand = useCallback((signal: AbortSignal) => client.getSignalQuality(deviceId, { signal }), [client, deviceId]);
  const info = useRequest(loadBand);
  const loadProfiles = useCallback((signal: AbortSignal) => client.getSatellites({ signal }), [client]);
  const profiles = useRequest<SatelliteList>(loadProfiles);
  const markers = allProfileMarkers(profiles.data);
  // While a pipeline reads from the receiver, its satellite names the band (task 271).
  const pipelines = usePipelines({ api: client, socket: services.socket });
  const running = runningBandOf(pipelines.status === 'ready' ? pipelines.list : null, profiles.data, deviceId);
  const mayControl = useCan('spectrum.control');
  const [source, setSource] = useState('custom');
  const [centerText, setCenterText] = useState('');
  const [widthText, setWidthText] = useState(String(DEFAULT_BAND_WIDTH_HZ / 1000));
  const select = useCommand((band: { centerHz: number; bandwidthHz: number }) => client.setQualityBand(deviceId, band));
  const clear = useCommand(() => client.clearQualityBand(deviceId));

  const marker = source.startsWith('profile:') ? markers[Number(source.slice('profile:'.length))] : undefined;
  const typedCenter = parseNumber(centerText);
  const centerHz = marker !== undefined ? marker.frequencyHz : typedCenter === null ? null : typedCenter * 1_000_000;
  const typedWidth = parseNumber(widthText);
  const widthHz = typedWidth === null ? null : typedWidth * 1000;
  const band = widthAccepted(widthHz) ? bandAround(centerHz, widthHz) : null;
  const band_ = info.data?.band ?? null;

  // The band of the running reception is selected once, as soon as it is known; a band already selected is kept.
  const selected = useRef<string | null>(null);
  const { run: selectBand } = select;
  const { reload: reloadBand } = info;
  const bandRead = info.status === 'success';
  const followCenter = running?.centerHz ?? null;
  const followWidth = running?.bandwidthHz ?? null;
  const currentCenter = band_?.centerHz ?? null;
  useEffect(() => {
    if (followCenter === null || followWidth === null || !mayControl || !bandRead) return;
    const key = `${deviceId}:${String(followCenter)}:${String(followWidth)}`;
    if (currentCenter !== null && Math.abs(currentCenter - followCenter) < 1) {
      selected.current = key;
      return;
    }
    if (selected.current === key) return;
    selected.current = key;
    void selectBand({ centerHz: followCenter, bandwidthHz: followWidth }).then((answer) => {
      if (answer !== null) {
        reloadBand();
        onChanged();
      }
    });
  }, [deviceId, followCenter, followWidth, mayControl, bandRead, currentCenter, selectBand, reloadBand, onChanged]);

  if (running !== null && mayControl) {
    const following = band_ !== null && Math.abs(band_.centerHz - running.centerHz) < 1;
    return (
      <div className="alignment-band">
        <p className="alignment-note">
          {t(following ? 'antennaAlignment.signal.bandRunning' : 'antennaAlignment.signal.bandRunningWaiting', {
            reception: running.reception,
            satellite: running.satellite,
            center: formatNumber(running.centerHz / 1_000_000, { maximumFractionDigits: 6 }),
            width: formatNumber(running.bandwidthHz / 1000, { maximumFractionDigits: 1 }),
          })}
        </p>
        {select.error !== null && (
          <Alert tone="error" title={t('antennaAlignment.signal.bandRefused')}>
            {presentApiError(select.error, i18n).message}
          </Alert>
        )}
      </div>
    );
  }

  return (
    <div className="alignment-band">
      <div className="alignment-source">
        {markers.length > 0 && (
          <Field label={t('antennaAlignment.signal.bandSource')}>
            {(control) => (
              <Select
                {...control}
                value={source}
                onChange={(event) => {
                  setSource(event.target.value);
                }}
              >
                <option value="custom">{t('antennaAlignment.signal.bandCustom')}</option>
                {markers.map((entry, index) => (
                  <option key={entry.name} value={`profile:${String(index)}`}>
                    {t('antennaAlignment.signal.bandOption', { name: entry.name, frequency: formatNumber(entry.frequencyHz / 1_000_000, { maximumFractionDigits: 4 }) })}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}
        {marker === undefined && (
          <Field label={t('antennaAlignment.signal.center')}>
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
        <Field label={t('antennaAlignment.signal.width')} error={widthHz !== null && !widthAccepted(widthHz) ? t('antennaAlignment.signal.widthOut') : undefined}>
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
      </div>
      <Can permission="spectrum.control">
      <div className="alignment-actions">
        <Button
          variant="primary"
          disabled={band === null || select.pending}
          onClick={() => {
            if (band !== null) {
              void select.run(band).then((answer) => {
                if (answer !== null) {
                  info.reload();
                  onChanged();
                }
              });
            }
          }}
        >
          {t('antennaAlignment.signal.measure')}
        </Button>
        {band_ !== null && (
          <Button
            disabled={clear.pending}
            onClick={() => {
              void clear.run().then((answer) => {
                if (answer !== null) {
                  info.reload();
                  onChanged();
                }
              });
            }}
          >
            {t('antennaAlignment.signal.stop')}
          </Button>
        )}
      </div>
      </Can>
      <p className="alignment-note">
        {band_ === null
          ? t('antennaAlignment.signal.noBand')
          : t('antennaAlignment.signal.bandNow', {
              center: formatNumber(band_.centerHz / 1_000_000, { maximumFractionDigits: 6 }),
              width: formatNumber(band_.bandwidthHz / 1000, { maximumFractionDigits: 1 }),
            })}
      </p>
      {(select.error ?? clear.error) !== null && (
        <Alert tone="error" title={t('antennaAlignment.signal.bandRefused')}>
          {presentApiError(select.error ?? clear.error, i18n).message}
        </Alert>
      )}
    </div>
  );
}
