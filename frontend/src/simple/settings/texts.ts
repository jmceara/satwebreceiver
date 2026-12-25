// SPDX-License-Identifier: GPL-3.0-or-later

import type { SdrDevice } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { cityAt, type City } from '../first-run/cities';
import type { Place } from './stationDocument';

/** "São Paulo, Brasil". */
export function useCityText(): (city: City) => string {
  const { t, language } = useI18n();
  return ({ names, country }) => {
    // The one country people know by its letters.
    const name = country === 'US' ? t('simpleApp.place.unitedStates') : new Intl.DisplayNames([language], { type: 'region' }).of(country);
    return t('simpleApp.place.cityText', { city: names[language], country: name ?? country });
  };
}

/** The place in words: the city, the closest one, or its coordinates far from every city of the list. */
export function usePlaceText(): (place: Place, marked?: boolean) => string {
  const { t, language, formatNumber } = useI18n();
  const cityText = useCityText();
  const degrees = (value: number) => formatNumber(Math.abs(value), { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  return (place, marked = false) => {
    const found = cityAt(place);
    if (marked) return found === null ? t('simpleApp.place.marked') : t('simpleApp.place.markedNear', { city: found.city.names[language] });
    if (found !== null) return found.exact ? cityText(found.city) : t('simpleApp.place.near', { city: cityText(found.city) });
    return t('simpleApp.place.text', {
      latitude: degrees(place.latitude),
      northSouth: t(place.latitude < 0 ? 'simpleApp.place.south' : 'simpleApp.place.north'),
      longitude: degrees(place.longitude),
      eastWest: t(place.longitude < 0 ? 'simpleApp.place.west' : 'simpleApp.place.east'),
    });
  };
}

/** The name of a receiver as a person knows it. A simulated one says so. */
export function useReceiverName(): (device: SdrDevice) => string {
  const { t } = useI18n();
  return (device) => {
    const name = device.remote?.name ?? device.model ?? device.id;
    return device.simulated ? t('simpleApp.receiver.simulated', { name }) : name;
  };
}

const TIME_KEY = new Map<number, TranslationKey>([
  [7, 'simpleApp.keep.week'],
  [30, 'simpleApp.keep.month'],
]);

/** A time in days in everyday words: "1 week", "1 month", otherwise the number of days. */
export function useKeptTime(): (days: number) => string {
  const { t } = useI18n();
  return (days) => {
    const key = TIME_KEY.get(days);
    return key === undefined ? t('simpleApp.keep.days', { count: Math.max(1, Math.round(days)) }) : t(key);
  };
}
