// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import { previewEnhancement, type ChainStep, type PreviewMeta, type PreviewResult } from '../../api/enhancement';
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

interface PictureOptions {
  /** Says what is asked for: the picture is asked for again when it changes, and a stale answer is ignored. */
  readonly identity: string;
  /** Asks for the picture; it must keep its identity while `identity` does. */
  readonly ask: (signal: AbortSignal) => Promise<PreviewResult>;
  /** There is nothing to ask for (the original is what the chain makes; the three sources are not known yet). */
  readonly idle: boolean;
  /** `false` asks for nothing (a value is not valid yet); the last picture stays. */
  readonly enabled?: boolean | undefined;
  /** Replaces the wait after the last change (tests). */
  readonly debounceMs?: number | undefined;
  /** Replaces the wait after a busy answer (tests); milliseconds. */
  readonly busyDelayMs?: number | undefined;
}

/**
 * The picture a server makes of what the operator is editing (tasks 096 and 104), asked for after the operator stops
 * changing it. A new change cancels the request in flight and its answer is ignored (`AbortController` and a request
 * counter); the previous picture stays on screen until the next one arrives. A busy server (the queue of the worker is
 * full) is waited out after its `Retry-After`, a bounded number of times; every other failure is returned as it is.
 * Nothing polls.
 */
export function usePictureRequest({
  identity,
  ask,
  idle,
  enabled = true,
  debounceMs = PREVIEW_DEBOUNCE_MS,
  busyDelayMs,
}: PictureOptions): PreviewState & { readonly retry: () => void } {
  const [attempt, setAttempt] = useState(0);
  const [settled, setSettled] = useState<Settled | null>(null);
  const [picture, setPicture] = useState<Picture | null>(null);
  const urlRef = useRef<string | null>(null);
  const counter = useRef(0);
  const key = `${identity}|${String(attempt)}`;

  useEffect(() => {
    if (idle || !enabled) return;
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
          result = await ask(signal);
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
  }, [idle, enabled, ask, debounceMs, busyDelayMs, key]);

  useEffect(
    () => () => {
      if (urlRef.current !== null) URL.revokeObjectURL(urlRef.current);
    },
    [],
  );

  const retry = useCallback(() => {
    setAttempt((value) => value + 1);
  }, []);

  if (idle) return { status: 'idle', picture: null, retry };
  if (!enabled) return { status: 'paused', picture, retry };
  if (settled !== null && settled.key === key) {
    if (settled.status === 'ready' && picture !== null) return { status: 'ready', picture, retry };
    if (settled.status === 'busy') return { status: 'busy', picture, retryInSeconds: settled.retryInSeconds, retry };
    if (settled.status === 'error') return { status: 'error', picture, error: settled.error, retry };
  }
  return { status: 'loading', picture, retry };
}

/**
 * The preview of a chain (task 096): the picture of the chain on the original reduced to a screen. See
 * {@link usePictureRequest} for how it is asked for.
 */
export function usePreview({
  productId,
  chain,
  maxSide,
  enabled = true,
  fetcher,
  debounceMs,
  busyDelayMs,
}: Options): PreviewState & { readonly retry: () => void } {
  const body = JSON.stringify(chain);
  const ask = useCallback(
    (signal: AbortSignal) => previewEnhancement(productId, JSON.parse(body) as ChainStep[], maxSide, signal, fetcher),
    [productId, body, maxSide, fetcher],
  );
  return usePictureRequest({
    identity: `${productId}|${String(maxSide)}|${body}`,
    ask,
    idle: chain.length === 0,
    enabled,
    debounceMs,
    busyDelayMs,
  });
}
