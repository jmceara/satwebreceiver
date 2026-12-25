// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import { isProductsChanged } from '../../api/guards';
import { PRODUCTS_CHANNEL, type ProductItem } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { usePageVisible } from '../../modules/spectrum/useSpectrumStream';
import { PICTURE_RULES } from '../settings/pictureTime';
import { useStation } from '../useStation';
import { dayRange, FULL_DISK, longitudeOf, type Day } from './pictures';

/** The page looks again by itself, for the minutes it shows and for a message it did not get. */
const LOOK_AGAIN_MS = 60_000;
/** Several files arrive together: one look after the last of them. */
const SETTLE_MS = 1_500;
const DAY_LIMIT = 100;

/** The animation that the same rule makes of the day is not one of its pictures. */
const COLOUR = { rule: [...PICTURE_RULES], type: ['enhanced'], region: [...FULL_DISK], media: 'image', sort: 'time', order: 'desc' } as const;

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
}

/** The colour pictures of the whole Earth that the station has. */
export function usePictures(day: Day) {
  const { services, reception } = useStation();
  const { api } = services;
  const now = useLook();
  const satellite = reception?.satellite ?? null;
  const request = useRequest(
    useCallback(
      async (signal: AbortSignal): Promise<Pictures> => {
        const last = async (of: { satellite?: string[] }) => (await api.getProducts({ ...COLOUR, ...of, limit: 1, offset: 0 }, { signal })).items[0] ?? null;
        // A satellite also relays pictures of its neighbours: the ones of the satellite chosen come first.
        const newest = (satellite === null ? null : await last({ satellite: [satellite] })) ?? (await last({}));
        if (newest === null) return { newest, today: [], chosen: [], day };
        const of = async (which: Day) => {
          const list = await api.getProducts({ ...COLOUR, ...dayRange(now, which), limit: DAY_LIMIT, offset: 0 }, { signal });
          const own = list.items.filter((item) => item.satellite === newest.satellite);
          // A scan coloured twice, by itself and again when older pictures were asked for, is one picture.
          return own.filter((item, index) => item.time !== own[index - 1]?.time).reverse();
        };
        const today = await of('today');
        return { newest, today, chosen: day === 'today' ? today : await of(day), day };
      },
      [api, day, now, satellite],
    ),
  );
  return { ...request, now };
}

/** The longitude of the satellite of a picture. */
export function useLongitude(satellite: string | null): number | null {
  const { services } = useStation();
  const { api } = services;
  const { data } = useRequest(useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]));
  return data === null ? null : longitudeOf(satellite, data.profiles);
}
