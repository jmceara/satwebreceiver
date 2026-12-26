// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ProductItem } from '../../../api/types';
import { useUntitledName } from '../../../components/productType';
import { serverClock } from '../../../i18n/serverClock';
import { useI18n } from '../../../i18n/useI18n';

/** The name of an image as the dashboard writes it: the satellite and the channel, else the product title. */
export function useImageName(): (product: ProductItem) => string {
  const { t } = useI18n();
  const untitled = useUntitledName();
  return useCallback(
    (product) => (product.channel === null ? untitled(product) : `${satelliteName(product.satellite ?? '')} ${t('gallery.channel', { channel: product.channel })}`.trim()),
    [t, untitled],
  );
}

/** `goes-19`, the identifier of a profile, as the satellite is written: `GOES-19`. A name that has capitals stays. */
export function satelliteName(id: string): string {
  return id === id.toLowerCase() ? id.toUpperCase() : id;
}

/** The time now, renewed twice a minute, for texts such as *2 minutes ago*. */
export function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => {
      setNow(Date.now());
    }, 30_000);
    return () => {
      window.clearInterval(timer);
    };
  }, []);
  return now;
}

/** `07:53`, UTC. */
export function clockOf(time: string | number): string {
  const date = new Date(time);
  return Number.isNaN(date.getTime()) ? '' : date.toISOString().slice(11, 16);
}

/** Whether two moments are on the same UTC day. */
export function sameDay(a: string | number, b: string | number): boolean {
  return Math.floor(new Date(a).getTime() / 86_400_000) === Math.floor(new Date(b).getTime() / 86_400_000);
}

/** `Dec 24` in the language of the page. */
export function useDayText(): (time: string | number) => string {
  const { language } = useI18n();
  return (time) => new Intl.DateTimeFormat(language, { month: 'short', day: 'numeric', timeZone: 'UTC' }).format(new Date(time));
}

/** `07:53 UTC`, with the day when it is not today. */
export function useShortTime(): (time: string, now: number) => string {
  const day = useDayText();
  const { language } = useI18n();
  return (time, now) => {
    const server = serverClock(language, time);
    return `${sameDay(time, now) ? '' : `${day(time)}, `}${clockOf(time)} UTC${server === null ? '' : ` · ${server}`}`;
  };
}
