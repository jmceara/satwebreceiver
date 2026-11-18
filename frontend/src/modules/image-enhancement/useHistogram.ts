// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import type { ChainStep, Histogram } from '../../api/enhancement';

/** The least wait after the last change before a histogram is asked for, in milliseconds. */
export const HISTOGRAM_DEBOUNCE_MS = 400;
/** Groups of values a histogram is drawn in. */
export const HISTOGRAM_BINS = 128;

export type HistogramState =
  | { readonly status: 'idle' }
  | { readonly status: 'loading'; readonly histogram: Histogram | null }
  | { readonly status: 'ready'; readonly histogram: Histogram }
  /** The server could not make it (busy, the original cannot be decoded, an operation refused it): nothing is drawn. */
  | { readonly status: 'unavailable'; readonly histogram: Histogram | null };

/** Asks the server for a histogram; absent when the service cannot (nothing is shown then). */
export type AskHistogram = (chain: readonly ChainStep[], maxSide: number, bins: number, signal: AbortSignal) => Promise<Histogram>;

interface Options {
  readonly productId: string;
  readonly chain: readonly ChainStep[];
  readonly maxSide: number;
  /** `false` asks for nothing (the chain is not valid yet); the last histogram stays. */
  readonly enabled: boolean;
  readonly ask?: AskHistogram | undefined;
  /** Replaces the wait after the last change (tests). */
  readonly debounceMs?: number | undefined;
}

/**
 * The histogram of the result of a chain (task 099), asked for after the operator stops changing it. A new change
 * cancels the request in flight and its answer is ignored; the previous histogram stays until the next arrives. A
 * failure is not an error screen: the preview already reports what is wrong with the chain, so the histogram says it
 * is unavailable. Nothing polls.
 */
export function useHistogram({ productId, chain, maxSide, enabled, ask, debounceMs = HISTOGRAM_DEBOUNCE_MS }: Options): HistogramState {
  const body = JSON.stringify(chain);
  const identity = `${productId}|${String(maxSide)}|${body}`;
  const [settled, setSettled] = useState<{ readonly identity: string; readonly histogram: Histogram | null } | null>(null);
  const [last, setLast] = useState<Histogram | null>(null);

  useEffect(() => {
    if (ask === undefined || !enabled) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      ask(JSON.parse(body) as ChainStep[], maxSide, HISTOGRAM_BINS, controller.signal).then(
        (histogram) => {
          if (controller.signal.aborted) return;
          setLast(histogram);
          setSettled({ identity, histogram });
        },
        () => {
          if (controller.signal.aborted) return;
          setSettled({ identity, histogram: null });
        },
      );
    }, debounceMs);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [ask, enabled, body, maxSide, identity, debounceMs]);

  if (ask === undefined) return { status: 'idle' };
  if (settled !== null && settled.identity === identity) {
    return settled.histogram === null ? { status: 'unavailable', histogram: last } : { status: 'ready', histogram: settled.histogram };
  }
  return enabled ? { status: 'loading', histogram: last } : { status: 'unavailable', histogram: last };
}
