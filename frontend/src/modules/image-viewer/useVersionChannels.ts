// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { ChainStep, EnhancementList } from '../../api/enhancement';
import type { ProductDetail } from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the lookup needs from the API: the derived versions of a product (task 096). */
export type VersionListApi = (id: string, options?: { readonly signal?: AbortSignal }) => Promise<EnhancementList>;

export interface VersionChannels {
  /** Channels of the image: 1 grayscale (also when it cannot be known), 3 RGB, 4 RGBA. */
  readonly channels: 1 | 3 | 4;
  /** The answer is still on its way: a derived version whose channels are not known yet. */
  readonly pending: boolean;
  /** The chain that made the version, when the server has it (task 248: the legend of its colours is that of its chain). */
  readonly chain: readonly ChainStep[] | null;
  /** The recipe of a version made of several images, when the server has it (task 449: the text that explains it). */
  readonly recipe: Readonly<Record<string, unknown>> | null;
}

interface Found {
  readonly channels: 1 | 3 | 4;
  readonly chain: readonly ChainStep[] | null;
  readonly recipe: Readonly<Record<string, unknown>> | null;
}

/**
 * The channels of a stored version (task 251). The product detail does not carry them: they are in the record
 * of the version, which the list of the versions of its original gives. A received image, or a service that
 * cannot answer (no `getEnhancements`, a failed request), is taken as grayscale: the readout and the Enhance
 * action are then those of a grayscale image, and the server refuses whatever does not apply.
 */
export function useVersionChannels(getEnhancements: VersionListApi | undefined, product: ProductDetail | undefined): VersionChannels {
  const original = product?.derivedFrom;
  const id = product?.id;
  const wants = getEnhancements !== undefined && original !== undefined && id !== undefined;
  const load = useCallback(
    (signal: AbortSignal): Promise<Found> =>
      wants
        ? getEnhancements(original, { signal }).then((list) => {
            const version = list.items.find((item) => item.id === id);
            return { channels: version?.channels ?? 1, chain: version?.chain ?? null, recipe: version?.recipe ?? null };
          })
        : Promise.resolve({ channels: 1, chain: null, recipe: null }),
    [wants, getEnhancements, original, id],
  );
  const request = useRequest(load);
  if (!wants) return { channels: 1, pending: false, chain: null, recipe: null };
  if (request.status === 'success') return { pending: false, ...request.data };
  return { channels: 1, pending: request.status === 'loading', chain: null, recipe: null };
}
