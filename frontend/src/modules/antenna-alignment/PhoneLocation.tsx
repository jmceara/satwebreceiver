// SPDX-License-Identifier: GPL-3.0-or-later

import { LocateFixed } from 'lucide-react';
import { useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Icon } from '../../components/Icon';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { formatDms } from './dms';
import { PositionError, type DetectedPosition, type PositionFailure, type PositionService } from './phoneSources';
import { formFromStation, isRegistered, stationFromForm } from './stationModel';

export type PhoneLocationApi = Pick<ApiClient, 'saveConfigSection'>;

const REASON_KEYS: Record<PositionFailure, TranslationKey> = {
  denied: 'antennaAlignment.phone.location.reasonDenied',
  unavailable: 'antennaAlignment.phone.location.reasonUnavailable',
  timeout: 'antennaAlignment.phone.location.reasonTimeout',
  insecure: 'antennaAlignment.phone.location.reasonInsecure',
  unsupported: 'antennaAlignment.phone.location.reasonUnsupported',
};

interface Props {
  readonly api: PhoneLocationApi;
  /** The `antenna` section as stored. */
  readonly section: Record<string, unknown>;
  readonly revision: string;
  readonly position: PositionService | null;
  /** Called after the station is saved, so the angles are read again. */
  readonly onSaved: () => void;
  readonly onOpenStation: () => void;
}

/**
 * The location step of the phone alignment: the registered station, or the position the phone finds. A detected
 * position is shown with its accuracy and is neither saved nor used until the operator confirms it; it is kept in
 * the state of this component only, never logged and never written anywhere else.
 */
export function PhoneLocation({ api, section, revision, position, onSaved, onOpenStation }: Props) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const [detecting, setDetecting] = useState(false);
  const [found, setFound] = useState<DetectedPosition | null>(null);
  const [failure, setFailure] = useState<PositionFailure | null>(position === null ? 'unsupported' : null);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<{ readonly tone: 'success' | 'error' | 'attention'; readonly text: string } | null>(null);

  const station = section.station;
  const registered = isRegistered(station);
  const stationName = typeof (station as { name?: unknown } | undefined)?.name === 'string' ? (station as { name: string }).name : '';

  const detect = () => {
    if (position === null) return;
    setDetecting(true);
    setFound(null);
    setFailure(null);
    setMessage(null);
    position.detect().then(
      (result) => {
        setFound(result);
        setDetecting(false);
      },
      (error: unknown) => {
        setFailure(error instanceof PositionError ? error.reason : 'unavailable');
        setDetecting(false);
      },
    );
  };

  const confirm = async () => {
    if (found === null) return;
    const form = formFromStation(station);
    const result = stationFromForm({
      ...form,
      latitude: String(Math.round(found.latitude * 1e6) / 1e6),
      longitude: String(Math.round(found.longitude * 1e6) / 1e6),
      // The height a browser reports is above the ellipsoid; it is written only when the browser knows it.
      ...(found.altitudeM === null ? {} : { altitude: String(Math.round(found.altitudeM)), altitudeReference: 'ellipsoid' as const }),
    });
    if (!result.ok) {
      setMessage({ tone: 'error', text: t('antennaAlignment.phone.location.saveFailed') });
      return;
    }
    setSaving(true);
    setMessage(null);
    try {
      await api.saveConfigSection('antenna', { ...section, station: result.station }, revision);
      setFound(null);
      setMessage({ tone: 'success', text: t('antennaAlignment.phone.location.saved') });
      onSaved();
    } catch (error) {
      setMessage(
        isApiClientError(error) && error.errorClass === 'conflict'
          ? { tone: 'attention', text: t('antennaAlignment.phone.location.conflict') }
          : { tone: 'error', text: `${t('antennaAlignment.phone.location.saveFailed')} ${presentApiError(error, i18n).message}` },
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.phone.location.title')} />
      <CardBody>
        <p role="status" data-testid="phone-station-status">
          <strong>{registered ? t('antennaAlignment.station.statusRegistered') : t('antennaAlignment.station.statusNone')}</strong>
          {registered && stationName !== '' && <> — {stationName}</>}
          {!registered && <> — {t('antennaAlignment.phone.location.noneText')}</>}
        </p>
        <div className="form-actions">
          <Button variant="secondary" disabled={detecting || position === null} onClick={detect}>
            <Icon icon={LocateFixed} /> {detecting ? t('antennaAlignment.phone.location.detecting') : t('antennaAlignment.phone.location.detect')}
          </Button>
          <Button variant="secondary" onClick={onOpenStation}>
            {t('antennaAlignment.phone.location.manual')}
          </Button>
        </div>
        {failure !== null && (
          <Alert tone="attention" title={t('antennaAlignment.phone.location.failedTitle')}>
            <span data-testid="phone-location-reason">{t(REASON_KEYS[failure])}</span> {t('antennaAlignment.phone.location.manualHint')}
          </Alert>
        )}
        {found !== null && (
          <div className="phone-found" data-testid="phone-found">
            <p>
              <strong>{t('antennaAlignment.phone.location.foundTitle')}</strong>
            </p>
            <p className="phone-found-value">
              {formatDms(found.latitude, 'latitude')} · {formatDms(found.longitude, 'longitude')}
            </p>
            <p className="field-note" data-testid="phone-accuracy">
              {found.accuracyM === null
                ? t('antennaAlignment.phone.location.accuracyNone')
                : t('antennaAlignment.phone.location.accuracy', { value: formatNumber(Math.round(found.accuracyM)) })}
            </p>
            <p className="field-note">{t('antennaAlignment.phone.location.confirmText')}</p>
            <Can permission="config.change">
              <div className="form-actions">
                <Button variant="primary" disabled={saving} onClick={() => void confirm()}>
                  {saving ? t('antennaAlignment.station.saving') : t('antennaAlignment.phone.location.use')}
                </Button>
                <Button
                  variant="secondary"
                  disabled={saving}
                  onClick={() => {
                    setFound(null);
                  }}
                >
                  {t('antennaAlignment.phone.location.discard')}
                </Button>
              </div>
            </Can>
          </div>
        )}
        {message !== null && <Alert tone={message.tone}>{message.text}</Alert>}
        <p className="field-note">{t('antennaAlignment.station.privacy')}</p>
      </CardBody>
    </Card>
  );
}
