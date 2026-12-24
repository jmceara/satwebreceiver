// SPDX-License-Identifier: GPL-3.0-or-later

import type { SdrDevice } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import type { Place } from './stationDocument';

/** "23.55° S, 46.63° W": enough to recognise the place, not its exact address. */
export function usePlaceText(): (place: Place) => string {
  const { t, formatNumber } = useI18n();
  const degrees = (value: number) => formatNumber(Math.abs(value), { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  return ({ latitude, longitude }) =>
    t('simpleApp.place.text', {
      latitude: degrees(latitude),
      northSouth: t(latitude < 0 ? 'simpleApp.place.south' : 'simpleApp.place.north'),
      longitude: degrees(longitude),
      eastWest: t(longitude < 0 ? 'simpleApp.place.west' : 'simpleApp.place.east'),
    });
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
