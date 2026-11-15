// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import { isApiClientError } from '../../api/errors';

/** A command the operator sends (connect, tune, change the FFT): pending while it runs, its error after. */
export interface Command<A extends readonly unknown[], R> {
  readonly pending: boolean;
  /** What the last attempt threw; cleared by the next attempt. */
  readonly error: unknown;
  /** Runs the command; resolves with its answer, or `null` when it failed (the error is in `error`). */
  readonly run: (...args: A) => Promise<R | null>;
}

export function useCommand<A extends readonly unknown[], R>(action: (...args: A) => Promise<R>): Command<A, R> {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const mounted = useRef(true);
  const latest = useRef(action);
  useEffect(() => {
    latest.current = action;
  });
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const run = useCallback(
    async (...args: A): Promise<R | null> => {
      setPending(true);
      setError(null);
      try {
        const answer = await latest.current(...args);
        if (mounted.current) setPending(false);
        return answer;
      } catch (thrown) {
        if (mounted.current) {
          setPending(false);
          // A request cancelled by the client itself is not a failure to show.
          if (!(isApiClientError(thrown) && thrown.kind === 'aborted')) setError(thrown);
        }
        return null;
      }
    },
    [],
  );
  return { pending, error, run };
}
