// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import { hasBand, type ChainStep, type LegendAnswer } from '../../api/enhancement';
import { useRequest } from '../../api/useRequest';

/** What the legend needs from the API: the legend and the caption facts of a chain on an original (task 248). */
export type LegendApi = (
  id: string,
  chain: readonly ChainStep[],
  maxTicks: number,
  options?: { readonly signal?: AbortSignal },
) => Promise<LegendAnswer>;

/** Ticks asked for: few enough to be read over a 360 px picture. */
export const LEGEND_TICKS = 5;

/**
 * The legend and the caption facts of a colour version (task 248), asked of the server for the chain that made it, on its
 * original. There is none for a version without a chain (a composition), for a version that already has the band burned in, or when
 * the service cannot answer: the viewer then shows nothing, never an invented scale.
 */
export function useVersionLegend(
  getLegend: LegendApi | undefined,
  original: string | undefined,
  chain: readonly ChainStep[] | null,
  colour: boolean,
): LegendAnswer | null {
  const wants = getLegend !== undefined && original !== undefined && chain !== null && chain.length > 0 && colour && !hasBand(chain);
  const load = useCallback(
    (signal: AbortSignal): Promise<LegendAnswer | null> =>
      wants ? getLegend(original, chain, LEGEND_TICKS, { signal }) : Promise.resolve(null),
    [wants, getLegend, original, chain],
  );
  const request = useRequest(load);
  return wants && request.status === 'success' ? request.data : null;
}
