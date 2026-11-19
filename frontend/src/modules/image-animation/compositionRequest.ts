// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What the comparison animations and the contact sheets send (task 250): the product lines, the way the
 * frames of the other lines are matched to the scans of the first one, and the three request bodies.
 * Pure functions; the dialog and the tests share them. The matching here only tells the person what to
 * expect: the server matches the frames itself, by the same rule (the closest frame within the tolerance).
 */
import type {
  AnimationExportFormat,
  CompositionLayout,
  CompositionLine,
  CompositionRange,
  ContactSheetCompositionRequest,
  LatestProduct,
  PanelsCompositionRequest,
  SeriesFrame,
  SeriesQuery,
  SheetFormat,
  TransitionCompositionRequest,
  TransitionStyle,
} from '../../api/types';
import { kindKey, MAX_RANGE_MS, splitKind, toApiTime } from './series';

/** The most bytes the label of a panel has. */
export const MAX_LABEL_BYTES = 64;
/** The fewest pictures of a contact sheet. */
export const MIN_SHEET_PICTURES = 2;

/** A product line of one satellite: a product kind (a product type, and the rule of automatic enhanced products), a channel and a region. */
export interface LineRef {
  readonly kind: string;
  readonly channel: string | null;
  readonly region: string | null;
}

/** A text that identifies a line among the lines of one satellite. */
export function lineKey(line: LineRef): string {
  return [line.kind, line.channel ?? '', line.region ?? ''].join('\u0001');
}

export function sameLine(a: LineRef, b: LineRef): boolean {
  return lineKey(a) === lineKey(b);
}

/** The line of a product of the latest images. */
export function lineOfProduct(
  product: Pick<LatestProduct, 'productType' | 'channel' | 'region' | 'rule'>,
): LineRef {
  return { kind: kindKey(product), channel: product.channel, region: product.region };
}

/** The product types of the pictures the station makes of other pictures: an animation or a contact sheet is not a line to compare. */
export const COMPOSED_TYPES: readonly string[] = ['animation', 'contact-sheet'];

/** The distinct product lines of `items` the station received, in the order of their first appearance. */
export function linesOf(items: readonly LatestProduct[]): readonly LineRef[] {
  const seen = new Set<string>();
  const lines: LineRef[] = [];
  for (const item of items) {
    if (COMPOSED_TYPES.includes(item.productType)) continue;
    const line = lineOfProduct(item);
    const key = lineKey(line);
    if (seen.has(key)) continue;
    seen.add(key);
    lines.push(line);
  }
  return lines;
}

function present(text: string | null): text is string {
  return text !== null && text !== '';
}

/** The line as the composition request names it: a channel or region that the product has not is left out, and so is an empty label. */
export function apiLine(satellite: string, line: LineRef, label: string): CompositionLine {
  const { productType, rule } = splitKind(line.kind);
  const text = label.trim();
  return {
    satellite,
    productType,
    ...(present(line.channel) && { channel: line.channel }),
    ...(present(line.region) && { region: line.region }),
    ...(rule !== null && { rule }),
    ...(text !== '' && { label: text }),
  };
}

/** The series query of a line over a range. */
export function seriesQueryOf(satellite: string, line: LineRef, from: Date, to: Date): SeriesQuery {
  const { productType, rule } = splitKind(line.kind);
  return {
    satellite,
    productType,
    channel: line.channel,
    region: line.region,
    from: toApiTime(from),
    to: toApiTime(to),
    ...(rule !== null && { rule }),
  };
}

/**
 * The range to read the frames of the other lines in: the range of the first line, widened by the
 * tolerance on both sides (a frame just outside the range can match a scan just inside it) and kept
 * within the longest range the server answers.
 */
export function matchRange(from: Date, to: Date, toleranceSeconds: number): { readonly from: Date; readonly to: Date } {
  const widen = toleranceSeconds * 1000;
  const start = from.getTime() - widen;
  const end = Math.min(to.getTime() + widen, start + MAX_RANGE_MS);
  return { from: new Date(start), to: new Date(end) };
}

/** The number of bytes of `text` in UTF-8, which is how the server limits a label. */
export function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/**
 * The frame of `frames` closest to `time` (milliseconds) and no further from it than the tolerance,
 * or `null`: where a line has no frame that close its panel is a gap, never the frame of another time.
 * Of two frames equally close the earlier is taken.
 */
export function closestFrame(
  frames: readonly SeriesFrame[],
  time: number,
  toleranceSeconds: number,
): SeriesFrame | null {
  let best: SeriesFrame | null = null;
  let bestDistance = Number.POSITIVE_INFINITY;
  for (const frame of frames) {
    const at = Date.parse(frame.time);
    if (Number.isNaN(at)) continue;
    const distance = Math.abs(at - time);
    if (distance < bestDistance) {
      best = frame;
      bestDistance = distance;
    }
  }
  return best !== null && bestDistance <= toleranceSeconds * 1000 ? best : null;
}

/** How the frames of one line match the scans of the first one. */
export interface LineMatch {
  /** The scans of the first line. */
  readonly total: number;
  /** The scans the line has a frame for. */
  readonly matched: number;
  /** The scans it has none for: its panel is a labelled gap there. */
  readonly gaps: number;
  /** The frame for each scan, in the order of the scans; `null` for a gap. */
  readonly frames: readonly (SeriesFrame | null)[];
}

/** The frame of `other` for each frame of `first`. */
export function matchLine(
  first: readonly SeriesFrame[],
  other: readonly SeriesFrame[],
  toleranceSeconds: number,
): LineMatch {
  const frames = first.map((scan) => closestFrame(other, Date.parse(scan.time), toleranceSeconds));
  const matched = frames.filter((frame) => frame !== null).length;
  return { total: first.length, matched, gaps: first.length - matched, frames };
}

/** The frames a transition animation has: for every scan, the first picture is held, changed into the second and the second held. */
export function transitionFrameTotal(
  scans: number,
  holdMs: number,
  transitionMs: number,
  fps: number,
): number {
  const frames = (milliseconds: number) => Math.max(1, Math.floor((milliseconds * fps + 500) / 1000));
  return scans * (2 * frames(holdMs) + frames(transitionMs));
}

/** The columns of a layout of panels. */
export function layoutColumns(layout: string): number {
  return layout === 'grid3x3' ? 3 : 2;
}

/** The columns of a contact sheet of `pictures`: as square as it can be, wider than tall. */
export function sheetColumns(pictures: number): number {
  let columns = 1;
  while (columns * columns < Math.max(1, pictures)) columns += 1;
  return columns;
}

/** One line of a panels request or a transition request, with the text of its panel. */
export interface LabelledLine {
  readonly line: LineRef;
  readonly label: string;
}

export interface PanelsSettings {
  readonly layout: CompositionLayout;
  readonly fps: number;
  readonly maxSide: number;
  readonly format: AnimationExportFormat;
  readonly dwellLastMs: number;
}

/** The request of a multi-panel animation: the first line sets the frames. */
export function buildPanelsRequest(
  satellite: string,
  range: CompositionRange,
  lines: readonly LabelledLine[],
  settings: PanelsSettings,
): PanelsCompositionRequest {
  return {
    kind: 'panels',
    range: { from: range.from, to: range.to },
    lines: lines.map((entry) => apiLine(satellite, entry.line, entry.label)),
    layout: settings.layout,
    fps: settings.fps,
    maxSide: settings.maxSide,
    format: settings.format,
    dwellLastMs: settings.dwellLastMs,
  };
}

export interface TransitionSettings {
  readonly style: TransitionStyle;
  readonly holdMs: number;
  readonly transitionMs: number;
  readonly fps: number;
  readonly maxSide: number;
  readonly format: AnimationExportFormat;
}

/** The request of a transition animation: the first line changes into the second once for every scan. */
export function buildTransitionRequest(
  satellite: string,
  range: CompositionRange,
  lines: readonly [LabelledLine, LabelledLine],
  settings: TransitionSettings,
): TransitionCompositionRequest {
  return {
    kind: 'transition',
    range: { from: range.from, to: range.to },
    lines: [
      apiLine(satellite, lines[0].line, lines[0].label),
      apiLine(satellite, lines[1].line, lines[1].label),
    ],
    transition: { style: settings.style, holdMs: settings.holdMs, transitionMs: settings.transitionMs },
    fps: settings.fps,
    maxSide: settings.maxSide,
    format: settings.format,
  };
}

/** One picture of a contact sheet: the product, and the text under it. */
export interface SheetPicture {
  readonly id: string;
  readonly label: string;
}

export interface SheetSettings {
  readonly maxSide: number;
  readonly format: SheetFormat;
}

/** The request of a contact sheet: the products in the order they are shown; the labels are sent only when there is one. */
export function buildContactSheetRequest(
  pictures: readonly SheetPicture[],
  settings: SheetSettings,
): ContactSheetCompositionRequest {
  const labels = pictures.map((picture) => (picture.label.trim() === '' ? null : picture.label.trim()));
  return {
    kind: 'contactSheet',
    productIds: pictures.map((picture) => picture.id),
    ...(labels.some((label) => label !== null) && { labels }),
    maxSide: settings.maxSide,
    format: settings.format,
  };
}
