// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

/** A measurement the station keeps a history of, as the options panel offers it. */
export interface SeriesChoice {
  readonly name: string;
  readonly unit: string;
}

/**
 * The real series list of the station (`GET /api/v1/metrics/series`) for the choosers of the `series` and `seriesList`
 * options (task 409). `unavailable`: the station has no history, or it could not be read; the panel then keeps a text field.
 */
export interface SeriesChoices {
  readonly status: 'loading' | 'ready' | 'unavailable';
  readonly series: readonly SeriesChoice[];
}

export const SeriesChoicesContext = createContext<SeriesChoices | null>(null);

export function useSeriesChoices(): SeriesChoices | null {
  return useContext(SeriesChoicesContext);
}
