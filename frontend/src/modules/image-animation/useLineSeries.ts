// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { ProductSeries } from '../../api/types';
import { type LineRef, lineKey, seriesQueryOf } from './compositionRequest';

/** The frames of one product line over a range, as they are read. */
export type LineSeriesState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown }
  | { readonly status: 'ready'; readonly series: ProductSeries };

export interface LineSeries {
  /** The state of a line that was asked for; `null` for one that was not. */
  readonly stateOf: (line: LineRef) => LineSeriesState | null;
  /** Reads a line again after it failed. */
  readonly reload: (line: LineRef) => void;
}

/**
 * The series (`GET /api/v1/products/series`) of the lines in `wanted`, each read once over `window` and
 * kept while the window stays the same. A line is read only when it is asked for, so the lines of a
 * satellite that nobody picks cost nothing. Nothing is read while `window` is `null`.
 */
export function useLineSeries(
  api: Pick<ApiClient, 'getProductSeries'>,
  satellite: string,
  window: { readonly from: Date; readonly to: Date } | null,
  wanted: readonly LineRef[],
): LineSeries {
  const { getProductSeries } = api;
  const windowKey = window === null ? '' : `${String(window.from.getTime())}/${String(window.to.getTime())}`;
  const [results, setResults] = useState<Readonly<Record<string, LineSeriesState>>>({});
  const requested = useRef(new Set<string>());
  const controller = useRef<AbortController | null>(null);
  const [turn, setTurn] = useState(0);
  const idOf = useCallback((line: LineRef) => `${satellite}\u0002${windowKey}\u0002${lineKey(line)}`, [satellite, windowKey]);

  useEffect(() => {
    controller.current = new AbortController();
    const done = requested.current;
    return () => {
      controller.current?.abort();
      done.clear();
    };
  }, []);

  const wantedKeys = wanted.map(lineKey).join('\u0003');
  useEffect(() => {
    const signal = controller.current?.signal;
    if (window === null || signal === undefined) return;
    for (const line of wanted) {
      const id = idOf(line);
      if (requested.current.has(id)) continue;
      requested.current.add(id);
      setResults((previous) => ({ ...previous, [id]: { status: 'loading' } }));
      getProductSeries(seriesQueryOf(satellite, line, window.from, window.to), { signal }).then(
        (series) => {
          if (signal.aborted) return;
          setResults((previous) => ({ ...previous, [id]: { status: 'ready', series } }));
        },
        (error: unknown) => {
          if (signal.aborted) return;
          setResults((previous) => ({ ...previous, [id]: { status: 'error', error } }));
        },
      );
    }
    // `wanted` is compared by the keys of its lines, which is what the effect reads of it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedKeys, windowKey, satellite, getProductSeries, idOf, turn]);

  const stateOf = useCallback((line: LineRef) => results[idOf(line)] ?? null, [results, idOf]);
  const reload = useCallback(
    (line: LineRef) => {
      requested.current.delete(idOf(line));
      setTurn((value) => value + 1);
    },
    [idOf],
  );
  return useMemo(() => ({ stateOf, reload }), [stateOf, reload]);
}
