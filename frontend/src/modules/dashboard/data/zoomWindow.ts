// SPDX-License-Identifier: GPL-3.0-or-later

import type { ZoomWindow } from '../../../shared/charts/HistoryChart';

/** The shortest window of the page, seconds. */
export const MIN_WINDOW_S = 120;

/** A window inside the range and not shorter than two minutes; nearly the whole range is no zoom. */
export function clampWindow(from: number, to: number, whole: ZoomWindow): ZoomWindow | null {
  const length = Math.min(whole[1] - whole[0], Math.max(MIN_WINDOW_S, to - from));
  if (length >= (whole[1] - whole[0]) * 0.985) return null;
  const start = Math.min(whole[1] - length, Math.max(whole[0], (from + to) / 2 - length / 2));
  return [start, start + length];
}

/** Half or twice the window: around its middle, or at the newest end when the whole range is shown. */
export function zoomedBy(factor: number, zoom: ZoomWindow | null, whole: ZoomWindow): ZoomWindow | null {
  const [from, to] = zoom ?? whole;
  const length = (to - from) * factor;
  if (zoom === null) return factor < 1 ? clampWindow(whole[1] - length, whole[1], whole) : null;
  const middle = (from + to) / 2;
  return clampWindow(middle - length / 2, middle + length / 2, whole);
}
