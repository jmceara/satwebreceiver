// SPDX-License-Identifier: GPL-3.0-or-later

import { Film } from 'lucide-react';
import { useMemo, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { ProductDetail } from '../../api/types';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { CompareDialog, type CompareServices } from '../image-animation/CompareDialog';
import { lineOfProduct } from '../image-animation/compositionRequest';
import { DEFAULT_DWELL_MS } from '../image-animation/playback';
import { DEFAULT_FPS } from '../image-animation/series';

/** What the comparison of two products in an animation or a contact sheet needs of the application (task 250); optional, so a screen without it offers no such action. */
export type CompareInAnimationApi = Partial<
  Pick<
    ApiClient,
    | 'getAnimationCapabilities'
    | 'createAnimationComposition'
    | 'getAnimationExport'
    | 'cancelAnimationExport'
    | 'getProductSeries'
    | 'getLatestProducts'
    | 'getCatalog'
  >
>;

/** The services of the dialog, or `null` when the application does not give every one of them. */
export function compareServicesOf(
  api: CompareInAnimationApi,
  socket: Pick<SocketClient, 'subscribe'> | undefined,
  pollMs: number | undefined,
): CompareServices | null {
  const { getAnimationCapabilities, createAnimationComposition, getAnimationExport, cancelAnimationExport, getProductSeries } = api;
  if (
    getAnimationCapabilities === undefined ||
    createAnimationComposition === undefined ||
    getAnimationExport === undefined ||
    cancelAnimationExport === undefined ||
    getProductSeries === undefined
  ) {
    return null;
  }
  return {
    api: {
      getAnimationCapabilities,
      createAnimationComposition,
      getAnimationExport,
      cancelAnimationExport,
      getProductSeries,
      ...(api.getLatestProducts !== undefined && { getLatestProducts: api.getLatestProducts }),
      ...(api.getCatalog !== undefined && { getCatalog: api.getCatalog }),
    },
    socket,
    pollMs,
  };
}

/** The UTC day of a time: from its midnight to the next one. */
function utcDay(time: string): { readonly from: Date; readonly to: Date } {
  const at = new Date(time);
  const from = Date.UTC(at.getUTCFullYear(), at.getUTCMonth(), at.getUTCDate());
  return { from: new Date(from), to: new Date(from + 24 * 3_600_000) };
}

interface CompareInAnimationProps {
  readonly services: CompareServices;
  readonly a: ProductDetail;
  readonly b: ProductDetail;
}

/**
 * The action of the comparison screen that makes an animation or a contact sheet of the two images: the
 * line of image A is the first line, the line of image B is the other one, over the UTC day of image A, and
 * the contact sheet is of the two images themselves (when they are renditions of one scan). It is offered
 * only for two products of the same satellite.
 */
export function CompareInAnimation({ services, a, b }: CompareInAnimationProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const satellite = a.satellite;
  const same = satellite !== null && b.satellite !== null && satellite.toLowerCase() === b.satellite.toLowerCase();
  const first = useMemo(() => lineOfProduct(a), [a]);
  const second = useMemo(() => lineOfProduct(b), [b]);
  const day = useMemo(() => utcDay(a.time), [a.time]);
  const pinned = useMemo(
    () => ({
      scan: { id: a.id, time: a.time, status: a.status },
      other: { line: second, id: b.id, time: b.time },
    }),
    [a.id, a.time, a.status, second, b.id, b.time],
  );
  if (!same) return null;
  return (
    <>
      <Button
        variant="secondary"
        aria-haspopup="dialog"
        onClick={() => {
          setOpen(true);
        }}
      >
        <Icon icon={Film} />
        {t('comparison.compareIn')}
      </Button>
      <CompareDialog
        open={open}
        onClose={() => {
          setOpen(false);
        }}
        services={services}
        satellite={satellite}
        first={first}
        from={day.from}
        to={day.to}
        fps={DEFAULT_FPS}
        dwellMs={DEFAULT_DWELL_MS}
        second={second}
        pinned={pinned}
      />
    </>
  );
}
