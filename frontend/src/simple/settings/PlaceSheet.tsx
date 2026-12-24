// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useState } from 'react';

import type { ConfigDocument } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import { parseCoordinate } from '../../modules/antenna-alignment/dms';
import { SimpleIcon } from '../icons';
import { SimpleNote } from '../pieces';
import { SimpleSheet } from '../SimpleSheet';
import { useStation } from '../useStation';
import { placeOf, savePlace, type Place } from './stationDocument';
import { usePlaceText } from './texts';
import { FailureNote, useSaving } from './useSaving';

const text = (value: number) => String(Math.round(value * 1e4) / 1e4);

/**
 * The place of the station: from the device or typed. The search of a city and the map of the mockup come with the first run
 * (task 440), in this same sheet.
 */
export function PlaceSheet({
  document,
  onClose,
  onSaved,
}: {
  readonly document: ConfigDocument;
  readonly onClose: () => void;
  readonly onSaved: () => void;
}) {
  const { t } = useI18n();
  const { services } = useStation();
  const placeText = usePlaceText();
  const id = useId();
  const stored = placeOf(document);
  const [latitude, setLatitude] = useState(stored === null ? '' : text(stored.latitude));
  const [longitude, setLongitude] = useState(stored === null ? '' : text(stored.longitude));
  const [altitude, setAltitude] = useState<number | null>(null);
  const [locating, setLocating] = useState<'idle' | 'asking' | 'refused'>('idle');
  const saving = useSaving(onSaved);

  const north = parseCoordinate(latitude, 'latitude');
  const east = parseCoordinate(longitude, 'longitude');
  const place: Place | null = north === null || east === null ? null : { latitude: north, longitude: east };

  const locate = () => {
    if (!('geolocation' in navigator)) {
      setLocating('refused');
      return;
    }
    setLocating('asking');
    navigator.geolocation.getCurrentPosition(
      ({ coords }) => {
        setLatitude(text(coords.latitude));
        setLongitude(text(coords.longitude));
        setAltitude(coords.altitude);
        setLocating('idle');
      },
      () => {
        setLocating('refused');
      },
      { enableHighAccuracy: true, timeout: 20_000 },
    );
  };

  return (
    <SimpleSheet
      title={t('simpleApp.place.title')}
      onClose={onClose}
      footer={
        <button
          type="button"
          className="sm-btn sm-primary"
          disabled={place === null || saving.busy}
          onClick={() => {
            if (place !== null) void saving.run(() => savePlace(services.api, document, { ...place, altitude }));
          }}
        >
          {t('simpleApp.place.use')}
        </button>
      }
    >
      {locating === 'refused' && (
        <SimpleNote tone="warn" icon="warning" title={t('simpleApp.place.refusedTitle')} alert>
          {t('simpleApp.place.refusedText')}
        </SimpleNote>
      )}
      {place !== null && (
        <SimpleNote tone="ok" icon="checkCircle" title={placeText(place)}>
          {t('simpleApp.place.enough')}
        </SimpleNote>
      )}
      <FailureNote failure={saving.failure} />
      <button type="button" className={place === null ? 'sm-btn sm-primary' : 'sm-btn'} disabled={locating === 'asking'} onClick={locate}>
        <SimpleIcon name="locate" />
        <span>{t(locating === 'asking' ? 'simpleApp.place.asking' : 'simpleApp.place.locate')}</span>
      </button>
      <div className="sm-pair">
        <div className="sm-field">
          <label htmlFor={`${id}-latitude`}>{t('simpleApp.place.latitude')}</label>
          <input
            id={`${id}-latitude`}
            autoComplete="off"
            value={latitude}
            aria-invalid={latitude.trim() !== '' && north === null}
            aria-describedby={`${id}-help`}
            onChange={(event) => {
              setLatitude(event.target.value);
              setAltitude(null);
            }}
          />
        </div>
        <div className="sm-field">
          <label htmlFor={`${id}-longitude`}>{t('simpleApp.place.longitude')}</label>
          <input
            id={`${id}-longitude`}
            autoComplete="off"
            value={longitude}
            aria-invalid={longitude.trim() !== '' && east === null}
            aria-describedby={`${id}-help`}
            onChange={(event) => {
              setLongitude(event.target.value);
              setAltitude(null);
            }}
          />
        </div>
      </div>
      <p className="sm-muted" id={`${id}-help`}>
        {t('simpleApp.place.help')}
      </p>
    </SimpleSheet>
  );
}
