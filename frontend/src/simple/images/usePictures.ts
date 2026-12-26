// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import { isProductsChanged } from '../../api/guards';
import { PRODUCTS_CHANNEL, type ProductItem } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { usePageVisible } from '../../modules/spectrum/useSpectrumStream';
import { PICTURE_TYPES } from '../pictureTypes';
import { useStation } from '../useStation';
import { dayRange, FULL_DISK, longitudeOf, type Day, type Span } from './pictures';

/** The page looks again by itself, for the minutes it shows and for a message it did not get. */
const LOOK_AGAIN_MS = 60_000;
/** Several files arrive together: one look after the last of them. */
const SETTLE_MS = 1_500;
const DAY_LIMIT = 100;
/** Pages of `DAY_LIMIT` asked for an animation of everything: about three weeks of one picture every half hour. */
const ALL_PAGES = 10;

/** The animation that the same rule makes of the day is not one of its pictures. */
const PICTURE = { type: ['enhanced'], region: [...FULL_DISK], media: 'image', sort: 'time', order: 'desc' } as const;

/** The time now, renewed every minute and when a picture arrives. */
function useLook() {
  const { services } = useStation();
  const { socket } = services;
  const visible = usePageVisible();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!visible) return undefined;
    const look = () => {
      setNow(Date.now());
    };
    let settle: ReturnType<typeof setTimeout> | null = null;
    const timer = setInterval(look, LOOK_AGAIN_MS);
    const unsubscribe = socket.subscribe(PRODUCTS_CHANNEL, isProductsChanged, {
      onEvent: () => {
        if (settle !== null) clearTimeout(settle);
        settle = setTimeout(look, SETTLE_MS);
      },
    });
    return () => {
      clearInterval(timer);
      if (settle !== null) clearTimeout(settle);
      unsubscribe();
    };
  }, [socket, visible]);
  return now;
}

export interface Pictures {
  readonly newest: ProductItem | null;
  /** Of the day asked for, oldest first, from the satellite of the newest one. */
  readonly today: readonly ProductItem[];
  readonly chosen: readonly ProductItem[];
  readonly day: Day;
  /** The rules they were asked for: after a change of type the previous answer stays until the next. */
  readonly made: string;
}

/** The pictures of the whole Earth that the station has of the type made by `rules`. */
export function usePictures(day: Day, rules: readonly string[] = PICTURE_TYPES[0].rules) {
  const { services, reception } = useStation();
  const { api } = services;
  const now = useLook();
  const satellite = reception?.satellite ?? null;
  const made = rules.join(',');
  const request = useRequest(
    useCallback(
      async (signal: AbortSignal): Promise<Pictures> => {
        const of_ = { ...PICTURE, rule: made.split(',') };
        const last = async (of: { satellite?: string[] }) => (await api.getProducts({ ...of_, ...of, limit: 1, offset: 0 }, { signal })).items[0] ?? null;
        // A satellite also relays pictures of its neighbours: the ones of the satellite chosen come first.
        const newest = (satellite === null ? null : await last({ satellite: [satellite] })) ?? (await last({}));
        if (newest === null) return { newest, today: [], chosen: [], day, made };
        const of = async (which: Day) => {
          const list = await api.getProducts({ ...of_, ...dayRange(now, which), limit: DAY_LIMIT, offset: 0 }, { signal });
          const own = list.items.filter((item) => item.satellite === newest.satellite);
          // A scan coloured twice, by itself and again when older pictures were asked for, is one picture.
          return own.filter((item, index) => item.time !== own[index - 1]?.time).reverse();
        };
        const today = await of('today');
        return { newest, today, chosen: day === 'today' ? today : await of(day), day, made };
      },
      [api, day, made, now, satellite],
    ),
  );
  return { ...request, now };
}

/**
 * The pictures of `span`, oldest first, for an animation opened at `at`: fixed while it plays, so a new picture does
 * not start it again. `null` while they are asked for.
 */
export function useSpanFrames(span: Span, rules: readonly string[], satellite: string | null, at: number) {
  const { services } = useStation();
  const { api } = services;
  const made = rules.join(',');
  const of = `${span}|${made}`;
  const request = useRequest(
    useCallback(
      async (signal: AbortSignal) => {
        const range = span === 'all' ? {} : dayRange(at, span);
        const query = { ...PICTURE, rule: made.split(','), ...(satellite === null ? {} : { satellite: [satellite] }), ...range };
        const items: ProductItem[] = [];
        for (let page = 0; page < (span === 'all' ? ALL_PAGES : 1); page += 1) {
          const list = await api.getProducts({ ...query, limit: DAY_LIMIT, offset: page * DAY_LIMIT }, { signal });
          items.push(...list.items);
          if (list.items.length < DAY_LIMIT) break;
        }
        // A scan coloured twice is one picture.
        const frames = items.filter((item, index) => item.time !== items[index - 1]?.time).reverse();
        return { of: `${span}|${made}`, frames };
      },
      [api, at, made, satellite, span],
    ),
  );
  return { ...request, frames: request.data?.of === of ? request.data.frames : null };
}

/** The longitude of the satellite of a picture. */
export function useLongitude(satellite: string | null): number | null {
  const { services } = useStation();
  const { api } = services;
  const { data } = useRequest(useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]));
  return data === null ? null : longitudeOf(satellite, data.profiles);
}
