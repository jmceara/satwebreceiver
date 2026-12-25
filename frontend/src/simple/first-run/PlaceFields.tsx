// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useState } from 'react';

import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon } from '../icons';
import { SimpleNote } from '../pieces';
import type { Place } from '../settings/stationDocument';
import { useCityText, usePlaceText } from '../settings/texts';
import { findCities } from './cities';
import { WorldMap } from './WorldMap';

/** A place being chosen: `altitude` only from the device, `marked` when it was pressed on the map. */
export interface ChosenPlace extends Place {
  readonly altitude: number | null;
  readonly marked?: boolean;
}

/** The question "where is the station": the device, a city or the map, and what was understood. First run and *Settings*. */
export function PlaceFields({ place, onChange }: { readonly place: ChosenPlace | null; readonly onChange: (place: ChosenPlace) => void }) {
  const { t } = useI18n();
  const placeText = usePlaceText();
  const cityText = useCityText();
  const id = useId();
  const [search, setSearch] = useState('');
  const [locating, setLocating] = useState<'idle' | 'asking' | 'refused'>('idle');
  const cities = findCities(search);

  const choose = (next: ChosenPlace) => {
    setLocating('idle');
    setSearch('');
    onChange(next);
  };
  const locate = () => {
    // Browsers give the location only on a protected address or on the computer itself: elsewhere they refuse.
    if (!('geolocation' in navigator)) {
      setLocating('refused');
      return;
    }
    setLocating('asking');
    navigator.geolocation.getCurrentPosition(
      ({ coords }) => {
        const round = (value: number) => Math.round(value * 1e4) / 1e4;
        choose({ latitude: round(coords.latitude), longitude: round(coords.longitude), altitude: coords.altitude });
      },
      () => {
        setLocating('refused');
      },
      { enableHighAccuracy: true, timeout: 20_000, maximumAge: 60_000 },
    );
  };

  return (
    <>
      {locating === 'refused' && (
        <SimpleNote tone="warn" icon="warning" title={t('simpleApp.place.refusedTitle')} alert>
          {t('simpleApp.place.refusedText')}
        </SimpleNote>
      )}
      <div className="sm-understood" aria-live="polite">
        {place !== null && (
          <SimpleNote tone="ok" icon="checkCircle" title={placeText(place, place.marked)}>
            {t('simpleApp.place.enough')}
          </SimpleNote>
        )}
      </div>
      <button type="button" className={place === null ? 'sm-btn sm-primary' : 'sm-btn'} disabled={locating === 'asking'} onClick={locate}>
        <SimpleIcon name="locate" />
        <span>{t(locating === 'asking' ? 'simpleApp.place.asking' : 'simpleApp.place.locate')}</span>
      </button>
      <div className="sm-field sm-search">
        <label htmlFor={id}>{t('simpleApp.place.city')}</label>
        <SimpleIcon name="find" />
        <input
          id={id}
          autoComplete="off"
          placeholder={t('simpleApp.place.example')}
          value={search}
          onChange={(event) => {
            setSearch(event.target.value);
          }}
        />
      </div>
      <div className="sm-found" role="status">
        {cities.length > 0 && (
          <ul className="sm-suggestions">
            {cities.map((city) => (
              <li key={`${city.country} ${city.names.en}`}>
                <button
                  type="button"
                  onClick={() => {
                    choose({ latitude: city.latitude, longitude: city.longitude, altitude: null });
                  }}
                >
                  {cityText(city)}
                </button>
              </li>
            ))}
          </ul>
        )}
        {cities.length === 0 && search.trim().length >= 2 && <p className="sm-muted">{t('simpleApp.place.unknownCity')}</p>}
      </div>
      <WorldMap
        place={place}
        onPick={(next) => {
          choose({ ...next, altitude: null, marked: true });
        }}
      />
    </>
  );
}
