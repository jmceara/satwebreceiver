// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import { previewEnhancement, type ChainStep, type PreviewMeta } from '../../api/enhancement';
import type { ApiClientError } from '../../api/errors';

/** The least wait after the last change before a preview is asked for, in milliseconds. */
export const PREVIEW_DEBOUNCE_MS = 300;
/** Times a busy answer (`429 image.enhancement_busy`) is waited out before it is shown as a failure. */
export const BUSY_RETRIES = 5;
/** The wait after a busy answer that sends no `Retry-After`, in seconds. */
const DEFAULT_RETRY_SECONDS = 2;
export const BUSY_CODE = 'image.enhancement_busy';

/** The last picture that came back: shown while the next one is made, so the area never blanks. */
export interface Picture {
  readonly url: string;
  readonly meta: PreviewMeta;
}

export type PreviewState =
  /** The chain is empty: there is nothing to ask for; the original is what the chain makes. */
  | { readonly status: 'idle'; readonly picture: null }
  | { readonly status: 'loading'; readonly picture: Picture | null }
  | { readonly status: 'ready'; readonly picture: Picture }
  /** The chain has a value the descriptors refuse: nothing is asked for until it is fixed; the last picture stays. */
  | { readonly status: 'paused'; readonly picture: Picture | null }
  /** The worker has its queue full; the request is made again after `retryInSeconds`. */
  | { readonly status: 'busy'; readonly picture: Picture | null; readonly retryInSeconds: number }
  | { readonly status: 'error'; readonly picture: Picture | null; readonly error: ApiClientError };

interface Options {
  readonly productId: string;
  /** The chain to preview, every step with every parameter; empty asks for nothing. */
  readonly chain: readonly ChainStep[];
  /** The longest side of the picture, in pixels. */
  readonly maxSide: number;
  /** `false` asks for nothing (the chain is not valid yet); the last picture stays. */
  readonly enabled?: boolean | undefined;
  /** Replaces `fetch` (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait after the last change (tests). */
  readonly debounceMs?: number | undefined;
  /** Replaces the wait after a busy answer (tests); milliseconds. */
  readonly busyDelayMs?: number | undefined;
}

type Settled =
  | { readonly key: string; readonly status: 'ready' }
  | { readonly key: string; readonly status: 'busy'; readonly retryInSeconds: number }
  | { readonly key: string; readonly status: 'error'; readonly error: ApiClientError };

function wait(milliseconds: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const timer = window.setTimeout(resolve, milliseconds);
    signal.addEventListener(
      'abort',
      () => {
        window.clearTimeout(timer);
        resolve();
      },
      { once: true },
    );
  });
}

/**
 * The preview of a chain (task 096): asks the server for the picture of the chain on the original reduced to a
 * screen, after the operator stops changing it. A new change cancels the request in flight and its answer is
 * ignored (`AbortController` and a request counter); the previous picture stays on screen until the next one
 * arrives. A busy server (the queue of the worker is full) is waited out after its `Retry-After`, a bounded
 * number of times; every other failure is returned as it is. Nothing polls.
 */
export function usePreview({
  productId,
  chain,
  maxSide,
  enabled = true,
  fetcher,
  debounceMs = PREVIEW_DEBOUNCE_MS,
  busyDelayMs,
}: Options): PreviewState & { readonly retry: () => void } {
  const [attempt, setAttempt] = useState(0);
  const [settled, setSettled] = useState<Settled | null>(null);
  const [picture, setPicture] = useState<Picture | null>(null);
  const urlRef = useRef<string | null>(null);
  const counter = useRef(0);
  const empty = chain.length === 0;
  const body = JSON.stringify(chain);
  const key = `${productId}|${String(maxSide)}|${body}|${String(attempt)}`;

  useEffect(() => {
    if (empty || !enabled) return;
    const controller = new AbortController();
    const { signal } = controller;
    counter.current += 1;
    const mine = counter.current;
    const current = () => !signal.aborted && counter.current === mine;
    const run = async () => {
      await wait(debounceMs, signal);
      for (let tries = 0; current(); tries += 1) {
        let result;
        try {
          result = await previewEnhancement(productId, JSON.parse(body) as ChainStep[], maxSide, signal, fetcher);
        } catch {
          return;
        }
        if (!current()) return;
        if (result.ok) {
          const created = URL.createObjectURL(result.blob);
          const old = urlRef.current;
          urlRef.current = created;
          if (old !== null) URL.revokeObjectURL(old);
          setPicture({ url: created, meta: result.meta });
          setSettled({ key, status: 'ready' });
          return;
        }
        if (result.error.code === BUSY_CODE && tries < BUSY_RETRIES) {
          const seconds = result.retryAfterSeconds ?? DEFAULT_RETRY_SECONDS;
          setSettled({ key, status: 'busy', retryInSeconds: seconds });
          await wait(busyDelayMs ?? seconds * 1_000, signal);
          continue;
        }
        setSettled({ key, status: 'error', error: result.error });
        return;
      }
    };
    void run();
    return () => {
      controller.abort();
    };
  }, [empty, enabled, body, productId, maxSide, fetcher, debounceMs, busyDelayMs, key]);

  useEffect(
    () => () => {
      if (urlRef.current !== null) URL.revokeObjectURL(urlRef.current);
    },
    [],
  );

  const retry = useCallback(() => {
    setAttempt((value) => value + 1);
  }, []);

  if (empty) return { status: 'idle', picture: null, retry };
  if (!enabled) return { status: 'paused', picture, retry };
  if (settled !== null && settled.key === key) {
    if (settled.status === 'ready' && picture !== null) return { status: 'ready', picture, retry };
    if (settled.status === 'busy') return { status: 'busy', picture, retryInSeconds: settled.retryInSeconds, retry };
    if (settled.status === 'error') return { status: 'error', picture, error: settled.error, retry };
  }
  return { status: 'loading', picture, retry };
}
