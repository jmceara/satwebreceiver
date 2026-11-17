// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

/** How the server says it served the image (`X-Image-Variant`): the stored file, a display rendition, or one with the areas not received transparent (task 094). */
export type ImageVariant = 'original' | 'display-rendition' | 'partial-rendition';

/** Times a display rendition that is not ready yet is asked for again, before the failure is shown. */
export const PREPARING_RETRIES = 30;
/** Wait between two attempts when the server gives no `Retry-After`, in milliseconds. */
export const PREPARING_RETRY_DELAY_MS = 2_000;

export type ImageContentState =
  | {
      readonly status: 'loading';
      /** Octets received, and the total when the server said it. */
      readonly loaded: number;
      readonly total: number | null;
      /** The server is making the display rendition: the request is repeated until it is ready. */
      readonly preparing: boolean;
    }
  | {
      readonly status: 'ready';
      /** Address of the image in memory (`blob:`), released when the content changes or the view is left. */
      readonly objectUrl: string;
      readonly variant: ImageVariant | null;
    }
  | {
      readonly status: 'error';
      /** The code of the error body, or `null` when none was sent. */
      readonly code: string | null;
      /** HTTP status; `null` when no answer arrived. */
      readonly httpStatus: number | null;
      /** The server was still preparing the rendition when the attempts ran out. */
      readonly notReady: boolean;
    };

interface Options {
  /** Replaces `fetch` (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait between attempts, in milliseconds (tests). */
  readonly retryDelayMs?: number | undefined;
  /**
   * Changes when the image may have changed on the server (an image in reception, task 094): the
   * image is loaded again, bypassing the browser cache. The first value (0) uses the cache as usual.
   */
  readonly revision?: number | undefined;
}

type Settled = ImageContentState & { readonly key: string };

const LOADING: ImageContentState = { status: 'loading', loaded: 0, total: null, preparing: false };

function variantOf(value: string | null): ImageVariant | null {
  return value === 'original' || value === 'display-rendition' || value === 'partial-rendition' ? value : null;
}

/** The `error.code` of an error body, or `null`. */
async function errorCodeOf(response: Response): Promise<string | null> {
  try {
    const body: unknown = await response.json();
    if (typeof body === 'object' && body !== null && 'error' in body) {
      const error = (body).error;
      if (typeof error === 'object' && error !== null && 'code' in error) {
        const code = (error).code;
        return typeof code === 'string' ? code : null;
      }
    }
  } catch {
    // Not an error body of the API: the status says what happened.
  }
  return null;
}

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
 * Loads the image at `src` into memory, with its progress, so the viewer can show how far it is and
 * say which variant it got. A display rendition the server is still making (`503`,
 * `image.rendition_not_ready`) is asked for again after `Retry-After`; every other failure is
 * reported with the code of the answer. The address in memory is released when `src` changes or the
 * view is left. `reload` starts again after a failure.
 */
export function useImageContent(
  src: string,
  { fetcher, retryDelayMs, revision = 0 }: Options = {},
): ImageContentState & { readonly reload: () => void } {
  const [attempt, setAttempt] = useState(0);
  const [settled, setSettled] = useState<Settled | null>(null);
  const key = `${src}#${String(attempt)}#${String(revision)}`;

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let created: string | null = null;
    const publish = (state: ImageContentState) => {
      if (!signal.aborted) setSettled({ ...state, key });
    };
    const load = async () => {
      const get = fetcher ?? ((input: RequestInfo | URL, init?: RequestInit) => window.fetch(input, init));
      for (let tries = 0; ; tries += 1) {
        let response: Response;
        try {
          response = await get(src, {
            signal,
            headers: { Accept: 'image/*' },
            ...(revision > 0 ? { cache: 'reload' as const } : {}),
          });
        } catch {
          publish({ status: 'error', code: null, httpStatus: null, notReady: false });
          return;
        }
        if (response.status === 503) {
          const code = await errorCodeOf(response);
          if (code === 'image.rendition_not_ready' && tries < PREPARING_RETRIES) {
            publish({ status: 'loading', loaded: 0, total: null, preparing: true });
            const header = Number(response.headers.get('Retry-After'));
            await wait(retryDelayMs ?? (header > 0 ? header * 1_000 : PREPARING_RETRY_DELAY_MS), signal);
            if (signal.aborted) return;
            continue;
          }
          publish({ status: 'error', code, httpStatus: 503, notReady: code === 'image.rendition_not_ready' });
          return;
        }
        if (!response.ok) {
          publish({ status: 'error', code: await errorCodeOf(response), httpStatus: response.status, notReady: false });
          return;
        }
        const length = Number(response.headers.get('Content-Length'));
        const total = Number.isFinite(length) && length > 0 ? length : null;
        const chunks: BlobPart[] = [];
        let loaded = 0;
        try {
          const reader = response.body?.getReader();
          if (reader === undefined) {
            chunks.push(await response.blob());
          } else {
            publish({ status: 'loading', loaded, total, preparing: false });
            for (;;) {
              const part = await reader.read();
              if (part.done) break;
              chunks.push(part.value);
              loaded += part.value.byteLength;
              publish({ status: 'loading', loaded, total, preparing: false });
            }
          }
        } catch {
          publish({ status: 'error', code: null, httpStatus: null, notReady: false });
          return;
        }
        if (signal.aborted) return;
        const blob = new Blob(chunks, { type: response.headers.get('Content-Type') ?? '' });
        created = URL.createObjectURL(blob);
        publish({ status: 'ready', objectUrl: created, variant: variantOf(response.headers.get('X-Image-Variant')) });
        return;
      }
    };
    void load();
    return () => {
      controller.abort();
      if (created !== null) URL.revokeObjectURL(created);
    };
  }, [src, attempt, key, fetcher, retryDelayMs, revision]);

  const reload = useCallback(() => {
    setAttempt((value) => value + 1);
  }, []);

  const current: ImageContentState = settled !== null && settled.key === key ? settled : LOADING;
  return { ...current, reload };
}
