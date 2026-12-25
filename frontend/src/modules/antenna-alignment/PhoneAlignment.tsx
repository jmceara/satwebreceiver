// SPDX-License-Identifier: GPL-3.0-or-later

import { Maximize2 } from 'lucide-react';
import { useCallback, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { useRequest } from '../../api/useRequest';
import type { OrbitalOverview, Pointing, SatelliteProfileView } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { HeadingDial } from '../../components/HeadingDial';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { StateBadge } from '../../components/StateBadge';
import { TiltGauge } from '../../components/TiltGauge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { usePhoneAddress } from '../../shared/phoneAddress';
import { PhoneCalibrationCard, type MagneticApi } from './PhoneCalibrationCard';
import { PhoneLocation } from './PhoneLocation';
import { PhoneOrbit } from './PhoneOrbit';
import { PointingFailure, type PointingApi } from './PointingPage';
import { pointingQuery, type PointingTab } from './pointingModel';
import { phonePointing } from './phonePointing';
import {
  FALLBACK_TOLERANCE_DEG,
  clearCalibration,
  compassQuality,
  loadCalibration,
  saveCalibration,
  DEFAULT_CALIBRATION,
  type CalibrationStore,
  type PhoneCalibration,
} from './phoneSensors';
import {
  browserOrientationSource,
  browserPositionService,
  type OrientationSource,
  type PositionService,
} from './phoneSources';
import { readPointing } from './satelliteModel';
import { useOrientation, type SensorStatus } from './useOrientation';
import { browserWakeRequest, useWakeLock, type WakeRequest } from './useWakeLock';

export type PhoneApi = PointingApi & MagneticApi & Pick<ApiClient, 'saveConfigSection' | 'refreshOrbital' | 'getStationCertificate'>;

/** The browser features of the page; tests give their own. */
export interface PhoneDevice {
  readonly orientation: OrientationSource | null;
  readonly position: PositionService | null;
  readonly wake: WakeRequest;
  /** Where the calibration is kept; `null` keeps it only while the page is open. */
  readonly store?: CalibrationStore | null;
}

/** The sensors, location and wake lock of this browser. */
export function browserDevice(): PhoneDevice {
  return { orientation: browserOrientationSource(), position: browserPositionService(), wake: browserWakeRequest() };
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

interface PageProps {
  readonly api: PhoneApi;
  readonly device?: PhoneDevice;
  readonly onOpenTab?: ((tab: PointingTab | 'signal') => void) | undefined;
  /** Opens the full-screen Point view (task 334); the button is absent without it. */
  readonly onOpenField?: (() => void) | undefined;
}

/** The phone page of the coarse alignment (task 259): where to point, and the phone's heading and tilt against it. */
export function PhoneAlignment({ api, device, onOpenTab, onOpenField }: PageProps) {
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadOverview = useCallback((signal: AbortSignal) => api.getOrbital({ signal }), [api]);
  const loadProfiles = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const config = useRequest(loadConfig);
  const overview = useRequest(loadOverview);
  const profiles = useRequest(loadProfiles);
  const [features] = useState<PhoneDevice>(() => device ?? browserDevice());
  if (config.data === null) {
    return config.status === 'error' ? <ErrorBlock error={config.error} onRetry={config.reload} /> : <LoadingIndicator />;
  }
  if (overview.data === null) {
    return overview.status === 'error' ? <ErrorBlock error={overview.error} onRetry={overview.reload} /> : <LoadingIndicator />;
  }
  if (profiles.data === null && profiles.status === 'loading') return <LoadingIndicator />;
  const antenna = isRecord(config.data.settings.antenna) ? config.data.settings.antenna : {};
  return (
    <PhoneView
      api={api}
      features={features}
      section={antenna}
      revision={config.data.revision}
      overview={overview.data}
      profiles={profiles.data?.profiles ?? []}
      reloadConfig={config.reload}
      reloadOverview={overview.reload}
      onOpenTab={onOpenTab}
      onOpenField={onOpenField}
    />
  );
}

interface ViewProps {
  readonly api: PhoneApi;
  readonly features: PhoneDevice;
  readonly section: Record<string, unknown>;
  readonly revision: string;
  readonly overview: OrbitalOverview;
  readonly profiles: readonly SatelliteProfileView[];
  readonly reloadConfig: () => void;
  readonly reloadOverview: () => void;
  readonly onOpenTab: ((tab: PointingTab | 'signal') => void) | undefined;
  readonly onOpenField: (() => void) | undefined;
}

function PhoneView({ api, features, section, revision, overview, profiles, reloadConfig, reloadOverview, onOpenTab, onOpenField }: ViewProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const target = readPointing(section.pointing).target;
  const [viewing, setViewing] = useState(target ?? '');
  const [calibration, setCalibration] = useState<PhoneCalibration>(() => loadCalibration(features.store));
  const sensors = useOrientation(features.orientation, calibration.edge);
  const address = usePhoneAddress(api);
  const wake = useWakeLock(features.wake);

  const load = useCallback((signal: AbortSignal) => api.getPointing(pointingQuery(viewing, undefined), { signal }), [api, viewing]);
  const request = useRequest(load);
  const reloadPointing = request.reload;
  const data: Pointing | null = request.status === 'error' ? null : request.data;

  const update = (next: PhoneCalibration) => {
    setCalibration(next);
    saveCalibration(next, features.store);
  };
  const reset = () => {
    clearCalibration(features.store);
    setCalibration(DEFAULT_CALIBRATION);
  };

  // Where to point and how far the phone is from it (the model shared with the full-screen view).
  const reading = sensors.status === 'live' ? sensors.reading : null;
  const { trueAzimuth, serverDeclination, magneticTarget, magneticFrom, elevationTarget, tolerance, toleranceDeg, heading, tilt, turn, lift } =
    phonePointing({ data, calibration, reading, antenna: section.antenna, profiles });

  const one = (value: number) => formatNumber(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const whole = (value: number) => formatNumber(Math.round(value), { maximumFractionDigits: 0 });
  const satellites = overview.satellites;
  const listed = satellites.some((satellite) => satellite.id === viewing);
  const open = (tab: PointingTab | 'signal') => () => {
    onOpenTab?.(tab);
  };
  // The shortcuts of the screen move to the card that does the work, which keeps the focus.
  const locationRef = useRef<HTMLDivElement>(null);
  const calibrationRef = useRef<HTMLDivElement>(null);
  const moveTo = (node: HTMLDivElement | null) => {
    if (node === null) return;
    node.scrollIntoView({ block: 'start' });
    node.focus({ preventScroll: true });
  };

  return (
    <div className="phone-page">
      <Card>
        <CardHeader title={t('antennaAlignment.phone.title')} />
        <CardBody>
          <p>{t('antennaAlignment.phone.intro')}</p>
          <p className="field-note">{t('antennaAlignment.phone.estimateNote')}</p>
          <Field label={t('antennaAlignment.pointing.satelliteLabel')} help={t('antennaAlignment.pointing.satelliteHelp')}>
            {(control) => (
              <Select
                {...control}
                value={viewing}
                onChange={(event) => {
                  setViewing(event.target.value);
                }}
              >
                {viewing === '' && <option value="">{t('antennaAlignment.pointing.satelliteNone')}</option>}
                {viewing !== '' && !listed && <option value={viewing}>{viewing}</option>}
                {satellites.map((satellite) => (
                  <option key={satellite.id} value={satellite.id}>
                    {satellite.name}
                  </option>
                ))}
              </Select>
            )}
          </Field>
          {request.status === 'error' && <PointingFailure error={request.error} onOpenTab={onOpenTab} />}
          {request.status === 'loading' && data === null && <LoadingIndicator />}
          {data !== null && data.visibility.state !== 'visible' && (
            <p>
              <StateBadge
                state="Warning"
                reason={t(data.visibility.state === 'belowHorizon' ? 'antennaAlignment.pointing.warnings.belowHorizon' : 'antennaAlignment.pointing.warnings.belowMask', {
                  mask: formatNumber(data.visibility.maskDeg, { maximumFractionDigits: 1 }),
                })}
              />
            </p>
          )}
          {data !== null && data.visibility.lowElevationWarning && (
            <p>
              <StateBadge
                state="Warning"
                reason={t('antennaAlignment.pointing.warnings.lowElevation', {
                  threshold: formatNumber(data.visibility.lowElevationThresholdDeg, { maximumFractionDigits: 1 }),
                })}
              />
            </p>
          )}
          {data === null && request.status !== 'loading' && (
            <p>
              <StateBadge state="Stopped" /> {t('antennaAlignment.phone.target.noStation')}
            </p>
          )}

          {/* The screen of the approved mockup (docs/frontend/mockups/antenna-alignment-phone.html): a dark panel that a
              phone held at arm length reads in the sun, with the compass, the target, the gauge and the large buttons. */}
          <div className="phone-panel" data-testid="phone-target">
            <div className="phone-panel-top">
              <span>{t('antennaAlignment.phone.panel.steps')}</span>
              <span data-testid="phone-panel-satellite">{data?.satellite.name ?? ''}</span>
            </div>
            <p className="phone-panel-estimate">
              {magneticFrom === 'server' && serverDeclination !== null
                ? t('antennaAlignment.phone.target.declinationUsed', { value: one(serverDeclination.deg), source: serverDeclination.source === 'operator input' ? t('antennaAlignment.pointing.declination.operatorInput') : serverDeclination.source })
                : magneticFrom === 'browser' && calibration.declinationDeg !== null
                  ? t('antennaAlignment.phone.target.declinationBrowser', { value: one(calibration.declinationDeg) })
                  : t('antennaAlignment.phone.target.declinationMissing')}
            </p>
            <section aria-labelledby="phone-dial-title" className="phone-dial">
              <h3 id="phone-dial-title" className="visually-hidden">
                {t('antennaAlignment.phone.sensors.headingTitle')}
              </h3>
              <HeadingDial headingDeg={heading} targetDeg={magneticTarget} toleranceDeg={toleranceDeg} />
              <p className={`phone-instruction${turn === null ? '' : turn.state === 'on' ? ' phone-on' : ' phone-off'}`} role="status" data-testid="phone-turn">
                {turn === null
                  ? magneticTarget === null && heading !== null
                    ? t('antennaAlignment.phone.sensors.needDeclination')
                    : t('antennaAlignment.phone.sensors.noHeading')
                  : turn.state === 'on'
                    ? t('antennaAlignment.phone.sensors.turnOn')
                    : t(turn.state === 'right' ? 'antennaAlignment.phone.sensors.turnRight' : 'antennaAlignment.phone.sensors.turnLeft', { value: whole(Math.abs(turn.deltaDeg)) })}
              </p>
            </section>

            <div className="phone-readout phone-readout-main">
              <span className="phone-readout-label">{t('antennaAlignment.phone.target.azimuthMagnetic')}</span>
              <span className="phone-readout-value phone-readout-big" data-testid="phone-target-magnetic">
                {magneticTarget === null ? t('antennaAlignment.phone.target.none') : t('antennaAlignment.pointing.units.degrees', { value: whole(magneticTarget) })}
              </span>
              <span className="phone-readout-note">
                {t('antennaAlignment.phone.target.azimuthTrue')}:{' '}
                <span data-testid="phone-target-true">
                  {trueAzimuth === null ? t('antennaAlignment.pointing.azimuth.undefined') : t('antennaAlignment.pointing.units.degrees', { value: one(trueAzimuth) })}
                </span>
              </span>
            </div>

            <section aria-labelledby="phone-tilt-title" className="phone-dial">
              <h3 id="phone-tilt-title" className="visually-hidden">
                {t('antennaAlignment.phone.sensors.tiltTitle')}
              </h3>
              <TiltGauge tiltDeg={tilt} targetDeg={elevationTarget} toleranceDeg={toleranceDeg} />
            </section>

            <div className="phone-readouts phone-readouts-pair">
              <div className="phone-readout">
                <span className="phone-readout-label">{t('antennaAlignment.phone.target.elevation')}</span>
                <span className="phone-readout-value" data-testid="phone-target-elevation">
                  {elevationTarget === null ? t('antennaAlignment.phone.target.none') : t('antennaAlignment.pointing.units.degrees', { value: whole(elevationTarget) })}
                </span>
              </div>
              <div className="phone-readout">
                <span className="phone-readout-label">{t('antennaAlignment.phone.sensors.tiltNow')}</span>
                <span className="phone-readout-value" data-testid="phone-tilt">
                  {tilt === null ? t('antennaAlignment.phone.target.none') : t('antennaAlignment.pointing.units.degrees', { value: whole(tilt) })}
                </span>
                <span className={`phone-instruction phone-instruction-small${lift === null ? '' : lift.state === 'on' ? ' phone-on' : ' phone-off'}`} role="status" data-testid="phone-lift">
                  {lift === null
                    ? t('antennaAlignment.phone.sensors.noTilt')
                    : lift.state === 'on'
                      ? t('antennaAlignment.phone.sensors.liftOn')
                      : t(lift.state === 'raise' ? 'antennaAlignment.phone.sensors.liftRaise' : 'antennaAlignment.phone.sensors.liftLower', { value: whole(Math.abs(lift.deltaDeg)) })}
                </span>
              </div>
            </div>

            <div className="phone-panel-buttons">
              {onOpenField !== undefined && (
                <button type="button" className="phone-big-button phone-big-button-go" onClick={onOpenField} data-testid="phone-open-field">
                  <Icon icon={Maximize2} /> {t('antennaAlignment.fieldView.openPoint')}
                </button>
              )}
              {sensors.status === 'live' || sensors.status === 'waiting' || sensors.status === 'noData' ? (
                <button type="button" className="phone-big-button" onClick={sensors.stop}>
                  {t('antennaAlignment.phone.sensors.stop')}
                </button>
              ) : (
                <button
                  type="button"
                  className="phone-big-button phone-big-button-go"
                  disabled={sensors.status === 'insecure' || sensors.status === 'unsupported' || sensors.status === 'requesting'}
                  onClick={() => {
                    void sensors.start();
                  }}
                >
                  {t('antennaAlignment.phone.sensors.start')}
                </button>
              )}
              <button
                type="button"
                className="phone-big-button"
                onClick={() => {
                  moveTo(calibrationRef.current);
                }}
              >
                {t('antennaAlignment.phone.actions.calibrate')}
              </button>
              <div className="phone-panel-pair">
                <button
                  type="button"
                  className="phone-big-button phone-big-button-small"
                  onClick={() => {
                    moveTo(locationRef.current);
                  }}
                >
                  {t('antennaAlignment.phone.actions.location')}
                </button>
                <button type="button" className="phone-big-button phone-big-button-small phone-big-button-go" onClick={open('signal')}>
                  {t('antennaAlignment.phone.sensors.toSignal')}
                </button>
              </div>
            </div>
          </div>

          <p className="field-note" data-testid="phone-tolerance">
            {tolerance !== null && tolerance.ok
              ? t('antennaAlignment.phone.target.toleranceEstimate', { half: one(tolerance.halfDeg), beamwidth: one(tolerance.beamwidthDeg) })
              : t('antennaAlignment.phone.target.toleranceFallback', { value: whole(FALLBACK_TOLERANCE_DEG) })}
          </p>
          <p className="field-note">
            {t('antennaAlignment.phone.target.elevationNote')} {t('antennaAlignment.phone.target.estimates')}
          </p>

          <SensorStatusView status={sensors.status} needsPermission={features.orientation?.needsPermission ?? false} />
          {sensors.status === 'insecure' && address.elsewhere && (
            <p>
              <a href={address.origin + window.location.pathname + window.location.search}>{t('antennaAlignment.phone.sensors.openSecure')}</a>
              {` ${t('antennaAlignment.phone.sensors.openSecureText')}`}
            </p>
          )}
          {reading !== null && !reading.absolute && (
            <Alert tone="attention">
              <span data-testid="phone-relative">{t('antennaAlignment.phone.sensors.relative')}</span>
            </Alert>
          )}
          {reading !== null && reading.absolute && (
            <p className="field-note" data-testid="phone-sensor-kind">
              {t('antennaAlignment.phone.sensors.absolute')}{' '}
              {reading.accuracyDeg === null
                ? t('antennaAlignment.phone.sensors.accuracyNone')
                : t('antennaAlignment.phone.sensors.accuracy', {
                    value: whole(reading.accuracyDeg),
                    word: t(`antennaAlignment.phone.calibration.qualityWords.${compassQuality(reading.accuracyDeg)}` as TranslationKey),
                  })}
            </p>
          )}
          <p className="field-note" data-testid="phone-wake">
            {t(wake === 'on' ? 'antennaAlignment.phone.wakeOn' : 'antennaAlignment.phone.wakeOff')}
          </p>
        </CardBody>
      </Card>

      <div ref={locationRef} tabIndex={-1} className="phone-anchor">
        <PhoneLocation
          api={api}
          section={section}
          revision={revision}
          position={features.position}
          onSaved={() => {
            reloadConfig();
            reloadPointing();
          }}
          onOpenStation={open('station')}
        />
      </div>

      <PhoneOrbit
        api={api}
        pointing={data}
        fetch={overview.fetch}
        onRefreshed={() => {
          reloadOverview();
          reloadPointing();
        }}
        onOpenOrbit={open('orbit')}
      />

      <div ref={calibrationRef} tabIndex={-1} className="phone-anchor">
        <PhoneCalibrationCard
          api={api}
          onModelUpdated={reloadPointing}
          calibration={calibration}
          onChange={update}
          onReset={reset}
          status={sensors.status}
          reading={sensors.reading}
          serverDeclination={serverDeclination}
        />
      </div>

      <Card>
        <CardHeader title={t('antennaAlignment.phone.limits.title')} />
        <CardBody>
          <p>{t('antennaAlignment.phone.limits.metal')}</p>
          <p>{t('antennaAlignment.phone.limits.aid')}</p>
          <p className="field-note">{t('antennaAlignment.phone.limits.https')}</p>
        </CardBody>
      </Card>
    </div>
  );
}

/** The standard state of the sensors (docs/frontend/navigation.md#standard-states), shown beside the words. */
const SENSOR_STATES: Readonly<Record<SensorStatus, 'Running' | 'Stopped' | 'Initializing' | 'Unsupported'>> = {
  insecure: 'Unsupported',
  unsupported: 'Unsupported',
  idle: 'Stopped',
  requesting: 'Initializing',
  denied: 'Stopped',
  waiting: 'Initializing',
  live: 'Running',
  noData: 'Stopped',
};

/** What the sensors are doing, in words, with the reason when they are not running. */
export function SensorStatusView({ status, needsPermission }: { readonly status: SensorStatus; readonly needsPermission: boolean }) {
  const { t } = useI18n();
  const keys: Record<SensorStatus, TranslationKey> = {
    insecure: 'antennaAlignment.phone.sensors.statusInsecure',
    unsupported: 'antennaAlignment.phone.sensors.statusUnsupported',
    idle: needsPermission ? 'antennaAlignment.phone.sensors.statusIdlePermission' : 'antennaAlignment.phone.sensors.statusIdle',
    requesting: 'antennaAlignment.phone.sensors.statusRequesting',
    denied: 'antennaAlignment.phone.sensors.statusDenied',
    waiting: 'antennaAlignment.phone.sensors.statusWaiting',
    live: 'antennaAlignment.phone.sensors.statusLive',
    noData: 'antennaAlignment.phone.sensors.statusNoData',
  };
  const blocking = status === 'insecure' || status === 'unsupported' || status === 'denied' || status === 'noData';
  const badge = <StateBadge state={SENSOR_STATES[status]} />;
  return blocking ? (
    <Alert tone="attention" title={t('antennaAlignment.phone.sensors.unavailableTitle')}>
      {badge} <span data-testid="phone-sensor-status">{t(keys[status])}</span>
    </Alert>
  ) : (
    <p role="status">
      {badge} <span data-testid="phone-sensor-status">{t(keys[status])}</span>
    </p>
  );
}
