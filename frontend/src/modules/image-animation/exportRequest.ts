// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What the export of an animation sends (task 222): the series that is shown, the frames of it that
 * are shown and the settings of the file. Pure functions; the dialog and the tests share them.
 */
import { serverOffsetMinutes } from '../../i18n/serverClock';
import type {
  AnimationExportFormat,
  AnimationExportRequest,
  AnimationExportSeries,
  AnimationLimitRange,
  SeriesFrame,
} from '../../api/types';
import { splitKind, toApiTime } from './series';

/** The settings of the file the person chooses. */
export interface ExportSettings {
  readonly format: AnimationExportFormat;
  /** Longest side of a frame, in pixels. */
  readonly maxSide: number;
  /** Frames per second. */
  readonly fps: number;
  /** How long the last frame is held, in milliseconds. */
  readonly dwellLastMs: number;
  /** Writes the time of each picture on its frame. */
  readonly writeTimes?: boolean | undefined;
}

/** The nearest value inside the range. */
export function clampTo(value: number, range: AnimationLimitRange): number {
  return Math.min(range.max, Math.max(range.min, value));
}

/** The series of the animation shown, as the export names it; a rule is part of the kind of the page. */
export function exportSeriesOf(
  product: {
    readonly satellite: string;
    /** The kind of the page: a product type, followed by the rule of automatic enhanced products when there is one. */
    readonly productType: string;
    readonly channel: string | null;
    readonly region: string | null;
  },
  from: Date,
  to: Date,
): AnimationExportSeries {
  const { productType, rule } = splitKind(product.productType);
  return {
    satellite: product.satellite,
    productType,
    ...(product.channel !== null && product.channel !== '' && { channel: product.channel }),
    ...(product.region !== null && product.region !== '' && { region: product.region }),
    ...(rule !== null && { rule }),
    from: toApiTime(from),
    to: toApiTime(to),
  };
}

/**
 * The window `[from, to)` of a range that holds every frame of `frames`: the range itself, widened to
 * the whole seconds of the frames that lie outside it.
 */
export function windowOf(
  range: { readonly from: string; readonly to: string },
  frames: readonly SeriesFrame[],
): { readonly from: string; readonly to: string } {
  let from = Date.parse(range.from);
  let to = Date.parse(range.to);
  for (const frame of frames) {
    const time = Date.parse(frame.time);
    if (Number.isNaN(time)) continue;
    from = Math.min(from, Math.floor(time / 1000) * 1000);
    to = Math.max(to, Math.floor(time / 1000) * 1000 + 1000);
  }
  return {
    from: Number.isNaN(from) ? range.from : toApiTime(new Date(from)),
    to: Number.isNaN(to) ? range.to : toApiTime(new Date(to)),
  };
}

/**
 * The request of the export of `frames`, the ones shown. A range that moves with the clock (the last
 * hours) may have left its first frame behind by the time the person asks, so the window of the
 * series is widened to hold every frame sent, whole seconds, the end excluded.
 */
function offsetOf(time: string | undefined) {
  const offset = time === undefined ? null : serverOffsetMinutes(time);
  return offset === null ? {} : { utcOffsetMinutes: offset };
}

export function buildExportRequest(
  series: AnimationExportSeries,
  frames: readonly SeriesFrame[],
  settings: ExportSettings,
): AnimationExportRequest {
  return {
    series: { ...series, ...windowOf(series, frames) },
    frameIds: frames.map((frame) => frame.id),
    fps: settings.fps,
    maxSide: settings.maxSide,
    format: settings.format,
    dwellLastMs: settings.dwellLastMs,
    ...(settings.writeTimes === true ? { writeTimes: true, ...offsetOf(frames[0]?.time) } : {}),
  };
}

/** A whole number of the field inside `range`, or `null` when the text is not one. */
export function parseWhole(text: string, range: AnimationLimitRange): number | null {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return value >= range.min && value <= range.max ? value : null;
}

/** A number of seconds of the field, as whole milliseconds inside `range`, or `null` when the text is not one. */
export function parseSeconds(text: string, range: AnimationLimitRange): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (!/^\d+(\.\d+)?$/.test(trimmed)) return null;
  const value = Math.round(Number(trimmed) * 1000);
  return value >= range.min && value <= range.max ? value : null;
}
