// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import { useRequest } from '../../api/useRequest';
import type { MagneticModelState } from '../../api/types';
import { Can } from '../../app/permissions';

import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { MountFigure } from './MountFigure';
import { MOUNT_EDGES, compassQuality, parseDeclination, type MountEdge, type PhoneCalibration } from './phoneSensors';
import type { SensorReading, SensorStatus } from './useOrientation';

/** What the calibration needs from the application: the magnetic model and its update. */
export type MagneticApi = Pick<ApiClient, 'getMagneticModel' | 'updateMagneticModel'>;

interface Props {
  readonly api: MagneticApi;
  /** The model was updated: the pointing is read again with its declination. */
  readonly onModelUpdated: () => void;
  readonly calibration: PhoneCalibration;
  readonly onChange: (next: PhoneCalibration) => void;
  readonly onReset: () => void;
  readonly status: SensorStatus;
  readonly reading: SensorReading | null;
  /** The declination of the server (east positive) and where it comes from, when the configuration has one. */
  readonly serverDeclination: { readonly deg: number; readonly source: string } | null;
}

/**
 * The guided calibration of the phone alignment (task 259): the compass (a figure 8 and the quality the sensor reports,
 * or the statement that the platform gives none), the declination check and the mounting offset (the edge of the phone
 * along the boresight and the tilt read on a level reference). The offsets stay in this browser; nothing is sent.
 */
export function PhoneCalibrationCard({ api, onModelUpdated, calibration, onChange, onReset, status, reading, serverDeclination }: Props) {
  const { t, formatNumber } = useI18n();
  const [compassDone, setCompassDone] = useState(false);
  const [levelSet, setLevelSet] = useState(false);
  const [declinationText, setDeclinationText] = useState(calibration.declinationDeg === null ? '' : String(calibration.declinationDeg));
  const live = status === 'live' && reading !== null;
  const quality = live ? compassQuality(reading.accuracyDeg) : 'unknown';
  const declinationProblem = declinationText.trim() !== '' && parseDeclination(declinationText) === null;

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.phone.calibration.title')} />
      <CardBody>
        <p>{t('antennaAlignment.phone.calibration.intro')}</p>

        <h3 className="phone-subheading">{t('antennaAlignment.phone.calibration.compassTitle')}</h3>
        <p>{t('antennaAlignment.phone.calibration.compassText')}</p>
        <p data-testid="phone-compass-quality" role="status">
          {!live
            ? t('antennaAlignment.phone.calibration.qualityNeedSensor')
            : reading.accuracyDeg === null
              ? t('antennaAlignment.phone.calibration.qualityNone')
              : t('antennaAlignment.phone.calibration.quality', {
                  value: formatNumber(Math.round(reading.accuracyDeg)),
                  word: t(`antennaAlignment.phone.calibration.qualityWords.${quality}` as TranslationKey),
                })}
        </p>
        <div className="form-actions">
          <Button
            variant="secondary"
            aria-pressed={compassDone}
            onClick={() => {
              setCompassDone(true);
            }}
          >
            {compassDone ? t('antennaAlignment.phone.calibration.compassDone') : t('antennaAlignment.phone.calibration.compassConfirm')}
          </Button>
        </div>

        <h3 className="phone-subheading">{t('antennaAlignment.phone.calibration.declinationTitle')}</h3>
        {serverDeclination !== null ? (
          <p data-testid="phone-declination-server">
            {t('antennaAlignment.phone.calibration.declinationServer', {
              value: formatNumber(serverDeclination.deg, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
              source: serverDeclination.source,
            })}
          </p>
        ) : (
          <>
            <p>{t('antennaAlignment.phone.calibration.declinationNone')}</p>
            <Field
              label={t('antennaAlignment.phone.calibration.declinationLabel')}
              help={t('antennaAlignment.phone.calibration.declinationHelp')}
              error={declinationProblem ? t('antennaAlignment.phone.calibration.declinationInvalid') : undefined}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  inputMode="decimal"
                  autoComplete="off"
                  value={declinationText}
                  onChange={(event) => {
                    const text = event.target.value;
                    setDeclinationText(text);
                    if (text.trim() === '') onChange({ ...calibration, declinationDeg: null });
                    else {
                      const parsed = parseDeclination(text);
                      if (parsed !== null) onChange({ ...calibration, declinationDeg: parsed });
                    }
                  }}
                />
              )}
            </Field>
          </>
        )}
        <p className="field-note">{t('antennaAlignment.phone.calibration.declinationCheck')}</p>
        <MagneticModelPanel api={api} onUpdated={onModelUpdated} />

        <h3 className="phone-subheading">{t('antennaAlignment.phone.calibration.mountTitle')}</h3>
        <p>{t('antennaAlignment.phone.calibration.mountText')}</p>
        <Field label={t('antennaAlignment.phone.calibration.edgeLabel')}>
          {(control) => (
            <Select
              {...control}
              value={calibration.edge}
              onChange={(event) => {
                onChange({ ...calibration, edge: event.target.value as MountEdge });
              }}
            >
              {MOUNT_EDGES.map((edge) => (
                <option key={edge} value={edge}>
                  {t(`antennaAlignment.phone.calibration.edges.${edge}` as TranslationKey)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <MountFigure edge={calibration.edge} />
        <p>{t('antennaAlignment.phone.calibration.levelText')}</p>
        <div className="form-actions">
          <Button
            variant="secondary"
            disabled={!live}
            onClick={() => {
              if (reading === null) return;
              onChange({ ...calibration, tiltZeroDeg: reading.tiltDeg });
              setLevelSet(true);
            }}
          >
            {t('antennaAlignment.phone.calibration.levelSet')}
          </Button>
        </div>
        <p className="field-note" data-testid="phone-level-state">
          {levelSet || calibration.tiltZeroDeg !== 0
            ? t('antennaAlignment.phone.calibration.levelValue', {
                value: formatNumber(calibration.tiltZeroDeg, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
              })
            : t('antennaAlignment.phone.calibration.levelNone')}
        </p>

        <Alert tone="info">{t('antennaAlignment.phone.calibration.stored')}</Alert>
        <div className="form-actions">
          <Button
            variant="danger"
            onClick={() => {
              setCompassDone(false);
              setLevelSet(false);
              setDeclinationText('');
              onReset();
            }}
          >
            {t('antennaAlignment.phone.calibration.reset')}
          </Button>
        </div>
      </CardBody>
    </Card>
  );
}

/**
 * The World Magnetic Model of the station (owner review 2026-11-21): which one is kept and until
 * when it is valid, and the button that downloads the current one from NOAA. With a valid model the
 * server gives the declination of the station itself; the button needs `satellites.manage`.
 */
function MagneticModelPanel({ api, onUpdated }: { readonly api: MagneticApi; readonly onUpdated: () => void }) {
  const i18n = useI18n();
  const { t, formatNumber, formatDateTime } = i18n;
  const load = useCallback((signal: AbortSignal) => api.getMagneticModel({ signal }), [api]);
  const request = useRequest(load);
  const [updated, setUpdated] = useState<MagneticModelState | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const model = updated ?? request.data;
  const year = (value: number | null) => (value === null ? '' : formatNumber(value, { maximumFractionDigits: 1, minimumFractionDigits: 1, useGrouping: false }));
  const when = (text: string | null) => {
    if (text === null) return '';
    const date = new Date(text);
    return Number.isNaN(date.getTime()) ? text : formatDateTime(date, 'local');
  };
  let line: string;
  if (model === null) line = request.status === 'error' ? t('antennaAlignment.phone.calibration.model.failed') : t('antennaAlignment.phone.calibration.model.loading');
  else if (model.state === 'available')
    line = t('antennaAlignment.phone.calibration.model.available', { name: model.name ?? '', until: year(model.validUntil), updated: when(model.updatedAt) });
  else if (model.state === 'expired')
    line = t('antennaAlignment.phone.calibration.model.expired', { name: model.name ?? '', until: year(model.validUntil) });
  else line = t('antennaAlignment.phone.calibration.model.missing');
  return (
    <div className="phone-model" data-testid="phone-magnetic-model">
      <p className="phone-model-title">{t('antennaAlignment.phone.calibration.model.title')}</p>
      <p data-testid="phone-magnetic-model-state" role="status">
        {line}
      </p>
      {model !== null && model.canUpdate && (
        <Can permission="satellites.manage">
          <div className="form-actions">
            <Button
              variant={model.state === 'available' ? 'secondary' : 'primary'}
              disabled={pending}
              data-testid="phone-magnetic-model-update"
              onClick={() => {
                setPending(true);
                setError(null);
                api.updateMagneticModel().then(
                  (next) => {
                    setUpdated(next);
                    setPending(false);
                    onUpdated();
                  },
                  (failure: unknown) => {
                    setError(failure);
                    setPending(false);
                  },
                );
              }}
            >
              {pending ? t('antennaAlignment.phone.calibration.model.updating') : t('antennaAlignment.phone.calibration.model.update')}
            </Button>
          </div>
        </Can>
      )}
      {error !== null && <Alert tone="error">{presentApiError(error, i18n).message}</Alert>}
      <p className="field-note">{t('antennaAlignment.phone.calibration.model.note', { source: model?.source ?? 'NOAA/NCEI' })}</p>
    </div>
  );
}
