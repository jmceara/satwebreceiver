// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import { isApiClientError } from './errors';

/**
 * State of a data request: what a screen needs to choose between the loading, error and data
 * patterns. `data` keeps the last successful value while a reload runs or fails, so the screen can
 * mark it stale instead of blanking it.
 */
export type RequestState<T> =
  | { readonly status: 'loading'; readonly data: T | null }
  | { readonly status: 'success'; readonly data: T }
  | { readonly status: 'error'; readonly error: unknown; readonly data: T | null };

export type RequestResult<T> = RequestState<T> & {
  /** Runs the request again; the state goes back to `loading` (the previous data is kept). */
  readonly reload: () => void;
};

type Outcome<T> =
  | { readonly ok: true; readonly data: T }
  | { readonly ok: false; readonly error: unknown };

interface Settled<T> {
  readonly load: unknown;
  readonly attempt: number;
  readonly outcome: Outcome<T>;
}

/**
 * Runs `load` when the screen appears, again when `load` changes or `reload()` is called, and
 * cancels it (through the `AbortSignal`) when the screen is left or the request is superseded.
 * `load` must be stable (`useCallback`, or a function outside the component). A cancelled request
 * never changes the state.
 */
export function useRequest<T>(load: (signal: AbortSignal) => Promise<T>): RequestResult<T> {
  const [attempt, setAttempt] = useState(0);
  const [settled, setSettled] = useState<Settled<T> | null>(null);
  const [lastData, setLastData] = useState<T | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    load(controller.signal).then(
      (data) => {
        if (controller.signal.aborted) return;
        setLastData(data);
        setSettled({ load, attempt, outcome: { ok: true, data } });
      },
      (error: unknown) => {
        if (controller.signal.aborted) return;
        // A request cancelled by the client itself is not a failure to show.
        if (isApiClientError(error) && error.kind === 'aborted') return;
        setSettled({ load, attempt, outcome: { ok: false, error } });
      },
    );
    return () => {
      controller.abort();
    };
  }, [load, attempt]);

  const reload = useCallback(() => {
    setAttempt((value) => value + 1);
  }, []);

  const current = settled !== null && settled.load === load && settled.attempt === attempt ? settled : null;
  if (current === null) return { status: 'loading', data: lastData, reload };
  if (current.outcome.ok) return { status: 'success', data: current.outcome.data, reload };
  return { status: 'error', error: current.outcome.error, data: lastData, reload };
}
