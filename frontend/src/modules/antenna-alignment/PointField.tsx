// SPDX-License-Identifier: GPL-3.0-or-later

import { Compass } from 'lucide-react';
import { useCallback, useState } from 'react';

import { useRequest } from '../../api/useRequest';
import type { Pointing } from '../../api/types';
import { Alert } from '../../components/Alert';
import { ErrorBlock } from '../../components/ErrorBlock';
import { HeadingDial } from '../../components/HeadingDial';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { TiltLevel } from '../../components/TiltLevel';
import { useI18n } from '../../i18n/useI18n';
import { FieldSheet } from './FieldSheet';
import { FieldView, type FieldMode } from './FieldView';
import { PhoneCalibrationCard } from './PhoneCalibrationCard';
import { SensorStatusView, browserDevice, type PhoneApi, type PhoneDevice } from './PhoneAlignment';
import { PointingFailure } from './PointingPage';
import { phonePointing } from './phonePointing';
import { pointingQuery } from './pointingModel';
import { DEFAULT_CALIBRATION, clearCalibration, loadCalibration, saveCalibration, type PhoneCalibration } from './phoneSensors';
import { readPointing } from './satelliteModel';
import { useOrientation } from './useOrientation';

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

interface PointFieldProps {
  readonly api: PhoneApi;
  readonly device?: PhoneDevice | undefined;
  readonly mode: FieldMode;
  readonly onMode: (mode: FieldMode) => void;
  readonly onExit: () => void;
}

/**
 * The full-screen Point mode of the phone (task 334): one large instruction, the compass dial with the target on its
 * ring, the tilt level, and the way to the Signal mode. The model is the one of the Phone tab (`phonePointing`); every
 * value is an estimate, and the sensors start only when the person presses the button, as on the tab.
 */
export function PointField({ api, device, mode, onMode, onExit }: PointFieldProps) {
  const { t } = useI18n();
  const [features] = useState<PhoneDevice>(() => device ?? browserDevice());
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadProfiles = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const config = useRequest(loadConfig);
  const profiles = useRequest(loadProfiles);
  const antennaSection = config.data !== null && isRecord(config.data.settings.antenna) ? config.data.settings.antenna : null;
  const target = antennaSection === null ? '' : (readPointing(antennaSection.pointing).target ?? '');
  const load = useCallback(
    (signal: AbortSignal) => api.getPointing(pointingQuery(target, undefined), { signal }),
    [api, target],
  );
  const request = useRequest(load);
  const data: Pointing | null = request.status === 'error' ? null : request.data;

  const [calibration, setCalibration] = useState<PhoneCalibration>(() => loadCalibration(features.store));
  const [sheet, setSheet] = useState(false);
  const sensors = useOrientation(features.orientation, calibration.edge);
  const reading = sensors.status === 'live' ? sensors.reading : null;
  const model = phonePointing({ data, calibration, reading, antenna: antennaSection?.antenna, profiles: profiles.data?.profiles ?? [] });

  const loading = config.status === 'loading' && config.data === null;
  const subtitle = data?.satellite.name ?? t('antennaAlignment.fieldView.noSatellite');

  const action = (
    <button
      type="button"
      className="field-view-icon"
      aria-label={t('antennaAlignment.phone.actions.calibrate')}
      title={t('antennaAlignment.phone.actions.calibrate')}
      aria-haspopup="dialog"
      onClick={() => {
        setSheet(true);
      }}
      data-testid="field-point-calibrate"
    >
      <Icon icon={Compass} />
    </button>
  );
  const calibrationSheet = (
    <FieldSheet
      open={sheet}
      title={t('antennaAlignment.phone.calibration.title')}
      closeLabel={t('common.close')}
      onClose={() => {
        setSheet(false);
      }}
    >
      <PhoneCalibrationCard
        api={api}
        onModelUpdated={request.reload}
        calibration={calibration}
        onChange={(next) => {
          setCalibration(next);
          saveCalibration(next, features.store);
        }}
        onReset={() => {
          clearCalibration(features.store);
          setCalibration(DEFAULT_CALIBRATION);
        }}
        status={sensors.status}
        reading={sensors.reading}
        serverDeclination={model.serverDeclination}
      />
    </FieldSheet>
  );

  let body;
  if (config.data === null && config.status === 'error') body = <ErrorBlock error={config.error} onRetry={config.reload} />;
  else if (loading) body = <LoadingIndicator />;
  else
    body = (
      <PointBody
        model={model}
        loading={request.status === 'loading' && data === null}
        failure={request.status === 'error' ? request.error : null}
        noTarget={data === null && request.status !== 'loading' && request.status !== 'error'}
        sensors={sensors}
        needsPermission={features.orientation?.needsPermission ?? false}
        onSignal={() => {
          onMode('signal');
        }}
      />
    );

  return (
    <FieldView mode={mode} onMode={onMode} onExit={onExit} subtitle={subtitle} action={action} sheet={calibrationSheet} wake={features.wake}>
      {body}
    </FieldView>
  );
}

interface BodyProps {
  readonly model: ReturnType<typeof phonePointing>;
  readonly loading: boolean;
  readonly failure: unknown;
  readonly noTarget: boolean;
  readonly sensors: ReturnType<typeof useOrientation>;
  readonly needsPermission: boolean;
  readonly onSignal: () => void;
}

function PointBody({ model, loading, failure, noTarget, sensors, needsPermission, onSignal }: BodyProps) {
  const { t, formatNumber } = useI18n();
  const whole = (value: number) => formatNumber(Math.round(value), { maximumFractionDigits: 0 });
  const { turn, lift, heading, tilt, magneticTarget, elevationTarget, toleranceDeg } = model;

  // Each axis as one line of text. A missing reading says why, in the words of the Phone tab.
  const turnText =
    turn === null
      ? magneticTarget === null && heading !== null
        ? t('antennaAlignment.phone.sensors.needDeclination')
        : t('antennaAlignment.phone.sensors.noHeading')
      : turn.state === 'on'
        ? t('antennaAlignment.fieldView.pointView.headingOn')
        : t(turn.state === 'right' ? 'antennaAlignment.phone.sensors.turnRight' : 'antennaAlignment.phone.sensors.turnLeft', { value: whole(Math.abs(turn.deltaDeg)) });
  const liftText =
    lift === null
      ? t('antennaAlignment.phone.sensors.noTilt')
      : lift.state === 'on'
        ? t('antennaAlignment.fieldView.pointView.tiltOn')
        : t(lift.state === 'raise' ? 'antennaAlignment.phone.sensors.liftRaise' : 'antennaAlignment.phone.sensors.liftLower', { value: whole(Math.abs(lift.deltaDeg)) });

  // The first axis that is off target is the instruction, the azimuth first; the other axis is the second line.
  let main: string;
  let second: string;
  let state: 'on' | 'off' | 'none';
  if (turn !== null && turn.state !== 'on') {
    main = turnText;
    second = liftText;
    state = 'off';
  } else if (lift !== null && lift.state !== 'on') {
    main = liftText;
    second = turnText;
    state = 'off';
  } else if (turn !== null && lift !== null) {
    main = t('antennaAlignment.phone.sensors.turnOn');
    second = t('antennaAlignment.fieldView.pointView.tolerance', { value: whole(toleranceDeg) });
    state = 'on';
  } else {
    main = turn === null ? turnText : liftText;
    second = turn === null && lift === null ? liftText : '';
    state = 'none';
  }
  if (turn === null && lift === null && sensors.status !== 'live') {
    // No sensor reading at all: the status below says why, the instruction only says there is no reading yet.
    main = t('antennaAlignment.phone.sensors.noHeading');
    second = t('antennaAlignment.phone.sensors.noTilt');
  }

  const startable = sensors.status === 'idle';
  return (
    <div className="field-point" data-testid="field-point">
      <p className={`field-point-main${state === 'on' ? ' phone-on' : state === 'off' ? ' phone-off' : ''}`} role="status" data-testid="field-point-instruction" data-state={state}>
        {main}
      </p>
      <p className="field-point-second" data-testid="field-point-second">
        {second}
      </p>

      <div className="field-point-dial">
        <HeadingDial headingDeg={heading} targetDeg={magneticTarget} toleranceDeg={toleranceDeg} />
        <p className="field-point-line" data-testid="field-point-target">
          {magneticTarget === null ? t('antennaAlignment.phone.target.none') : t('antennaAlignment.fieldView.pointView.target', { value: whole(magneticTarget) })}
        </p>
      </div>

      <div className="field-point-level">
        <TiltLevel tiltDeg={tilt} targetDeg={elevationTarget} toleranceDeg={toleranceDeg} />
        <div className="field-point-levelrow">
          <span data-testid="field-point-tilt">{tilt === null ? t('antennaAlignment.phone.target.none') : t('antennaAlignment.fieldView.pointView.tilt', { value: whole(tilt) })}</span>
          <span data-testid="field-point-elevation">
            {elevationTarget === null ? t('antennaAlignment.phone.target.none') : t('antennaAlignment.fieldView.pointView.target', { value: whole(elevationTarget) })}
          </span>
        </div>
      </div>

      {loading && <LoadingIndicator />}
      {failure !== null && <PointingFailure error={failure} onOpenTab={undefined} />}
      {noTarget && <p className="field-point-line">{t('antennaAlignment.phone.target.noStation')}</p>}

      {sensors.status !== 'live' && <SensorStatusView status={sensors.status} needsPermission={needsPermission} />}
      {sensors.status === 'live' && sensors.reading !== null && !sensors.reading.absolute && (
        <Alert tone="attention">
          <span data-testid="field-point-relative">{t('antennaAlignment.phone.sensors.relative')}</span>
        </Alert>
      )}

      <div className="field-point-actions">
        {startable && (
          <button
            type="button"
            className="phone-big-button phone-big-button-go"
            onClick={() => {
              void sensors.start();
            }}
            data-testid="field-point-start"
          >
            {t('antennaAlignment.phone.sensors.start')}
          </button>
        )}
        <button type="button" className="phone-big-button phone-big-button-go" onClick={onSignal} data-testid="field-point-signal">
          {t('antennaAlignment.phone.sensors.toSignal')}
        </button>
      </div>
      <p className="field-note" data-testid="field-point-estimate">
        {t('antennaAlignment.fieldView.pointView.estimate')}
      </p>
    </div>
  );
}
