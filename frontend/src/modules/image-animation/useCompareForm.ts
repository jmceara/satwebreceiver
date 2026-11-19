// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useMemo, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type {
  AnimationCapabilities,
  AnimationCompositionRequest,
  AnimationExportFormat,
  CompositionLayout,
  LatestProduct,
  ProductStatus,
  SeriesFrame,
  SheetFormat,
  TransitionStyle,
} from '../../api/types';
import {
  buildContactSheetRequest,
  buildPanelsRequest,
  buildTransitionRequest,
  closestFrame,
  type LabelledLine,
  type LineMatch,
  type LineRef,
  lineKey,
  linesOf,
  MAX_LABEL_BYTES,
  matchLine,
  matchRange,
  sameLine,
  transitionFrameTotal,
  utf8Length,
} from './compositionRequest';
import { clampTo, parseSeconds, parseWhole, windowOf } from './exportRequest';
import { type LineSeriesState, useLineSeries } from './useLineSeries';

export type CompareKind = 'panels' | 'transition' | 'contactSheet';
export const COMPARE_KINDS: readonly CompareKind[] = ['panels', 'transition', 'contactSheet'];

/** The size a composition has when the person asks for none, in pixels of the longest side. */
export const DEFAULT_COMPOSITION_SIDE = 768;
/** The fewest frames of the first line an animation needs. */
export const MIN_ANIMATION_FRAMES = 2;
/** The fewest pictures of a contact sheet. */
export const MIN_SHEET_PICTURES = 2;

/**
 * Products the caller already chose (the two images of the comparator): the first is the scan the contact
 * sheet starts from, the second is the rendition of the other line, used while it is within the tolerance.
 */
export interface PinnedProducts {
  readonly scan: { readonly id: string; readonly time: string; readonly status: ProductStatus };
  readonly other: { readonly line: LineRef; readonly id: string; readonly time: string };
}

export interface CompareInputs {
  readonly api: Pick<ApiClient, 'getProductSeries'>;
  /** The dialog is open: nothing is read while it is not. */
  readonly enabled: boolean;
  readonly satellite: string;
  /** The line that is animated: always the first one. */
  readonly first: LineRef;
  /** The range shown; `to` is excluded. */
  readonly from: Date;
  readonly to: Date;
  /** The frames of the first line in the range, oldest first, when the caller has them; `null`: they are read. */
  readonly firstFrames: readonly SeriesFrame[] | null;
  /** The speed of the player: the default of an animation. */
  readonly fps: number;
  /** The pause of the player on the last frame: the default of the panels. */
  readonly dwellMs: number;
  /** The product lines of the satellite; `null` while they are not known. */
  readonly items: readonly LatestProduct[] | null;
  /** The line the person most likely wants beside the first. */
  readonly second: LineRef | null;
  readonly pinned: PinnedProducts | null;
  readonly caps: AnimationCapabilities | null;
}

/** What the person changed; what is absent has its default. Numbers are the text of their field. */
interface Edits {
  readonly kind?: CompareKind;
  readonly layout?: string;
  /** The keys of the extra lines of the panels and of the contact sheet. */
  readonly extras?: readonly string[];
  readonly second?: string;
  readonly labels: Readonly<Record<string, string>>;
  readonly format?: AnimationExportFormat;
  readonly sheetFormat?: SheetFormat;
  readonly side?: string;
  readonly speed?: string;
  readonly pause?: string;
  readonly style?: string;
  readonly hold?: string;
  readonly change?: string;
  readonly scan?: string;
}

/** A line's frames matched to the scans of the first line. */
export interface LineMatching {
  readonly line: LineRef;
  readonly state: LineSeriesState | null;
  readonly match: LineMatch | null;
  readonly truncated: boolean;
}

/** The picture of one line for the scan of a contact sheet. */
export type Rendition =
  | { readonly status: 'loading' }
  | { readonly status: 'error' }
  | { readonly status: 'none' }
  | { readonly status: 'ready'; readonly id: string; readonly time: string; readonly distanceSeconds: number };

export interface PreviewPicture {
  readonly key: string;
  readonly line: LineRef;
  /** The preview of the product to draw; `null` for a gap: the line has no frame for this scan. */
  readonly id: string | null;
  readonly label: string;
}

export type BlockerCode =
  | 'loading'
  | 'noOtherLine'
  | 'tooFewFrames'
  | 'layoutCount'
  | 'noMatch'
  | 'tooManyFrames'
  | 'sheetCount'
  | 'sheetLoading'
  | 'noScan'
  | 'invalid'
  | 'label'
  | 'noFormat';

/** Why the composition cannot be started, with the figures the sentence needs. */
export interface Blocker {
  readonly code: BlockerCode;
  readonly count?: number;
  readonly max?: number;
}

/** What follows from the choices and the data: the matching, the scan, the preview and the request. */
export interface CompareDerived {
  readonly caps: AnimationCapabilities;
  readonly others: readonly LineRef[];
  readonly frames: readonly SeriesFrame[];
  /** The first line's frames are still being read. */
  readonly framesLoading: boolean;
  readonly framesError: unknown;
  readonly kind: CompareKind;
  /** The contact sheet is not offered: the two products given are further apart than the tolerance. */
  readonly sheetTooFar: boolean;
  readonly layout: string;
  readonly capacity: number;
  /** The extra lines of the panels and the sheet, in the order of the lines. */
  readonly extras: readonly LineRef[];
  readonly second: LineRef | null;
  readonly format: AnimationExportFormat;
  readonly sheetFormat: SheetFormat;
  readonly side: string;
  readonly speed: string;
  readonly pause: string;
  readonly style: string;
  readonly hold: string;
  readonly change: string;
  readonly labels: Readonly<Record<string, string>>;
  readonly labelTooLong: (line: LineRef) => boolean;
  readonly parsed: {
    readonly maxSide: number | null;
    readonly fps: number | null;
    readonly dwellLastMs: number | null;
    readonly holdMs: number | null;
    readonly transitionMs: number | null;
  };
  /** The lines whose frames are matched in this kind, with the matching. */
  readonly matchings: readonly LineMatching[];
  readonly matchingOf: (line: LineRef) => LineMatching;
  readonly scan: SeriesFrame | null;
  readonly scanIndex: number;
  readonly renditionOf: (line: LineRef) => Rendition;
  /** The pictures of the preview, the first line's first. */
  readonly pictures: readonly PreviewPicture[];
  readonly blockers: readonly Blocker[];
  readonly request: AnimationCompositionRequest | null;
  /** The frames a transition would have, when it can be counted. */
  readonly transitionFrames: number | null;
}

export interface CompareForm {
  readonly derived: CompareDerived | null;
  readonly setKind: (kind: CompareKind) => void;
  readonly setLayout: (layout: string) => void;
  readonly setExtra: (line: LineRef, on: boolean) => void;
  readonly setSecond: (line: LineRef) => void;
  readonly setLabel: (line: LineRef, text: string) => void;
  readonly setFormat: (format: AnimationExportFormat) => void;
  readonly setSheetFormat: (format: SheetFormat) => void;
  readonly setSide: (text: string) => void;
  readonly setSpeed: (text: string) => void;
  readonly setPause: (text: string) => void;
  readonly setStyle: (style: string) => void;
  readonly setHold: (text: string) => void;
  readonly setChange: (text: string) => void;
  readonly setScan: (id: string) => void;
  readonly reload: (line: LineRef) => void;
}

const NO_FRAMES: readonly SeriesFrame[] = [];

function byTime(a: SeriesFrame, b: SeriesFrame): number {
  return Date.parse(a.time) - Date.parse(b.time);
}

/**
 * The state of the dialog that makes a comparison animation or a contact sheet (task 250): what the
 * person chose, the frames of the lines they chose read from the server, how those frames match the
 * scans of the first line, and the request that follows. Nothing is sent from here; the dialog does it.
 */
export function useCompareForm(inputs: CompareInputs): CompareForm {
  const { api, enabled, satellite, first, from, to, firstFrames, caps, items, pinned } = inputs;
  const [edits, setEdits] = useState<Edits>({ labels: {} });
  const patch = useCallback((changes: Partial<Edits>) => {
    setEdits((previous) => ({ ...previous, ...changes }));
  }, []);

  const lines = useMemo(() => (items === null ? [] : linesOf(items)), [items]);
  const others = useMemo(() => lines.filter((line) => !sameLine(line, first)), [lines, first]);
  const tolerance = caps?.composition.toleranceSeconds ?? null;

  // The frames of the first line: the ones the screen has, or the ones read for the range.
  const exact = useMemo(() => ({ from, to }), [from, to]);
  const firstSeries = useLineSeries(api, satellite, enabled && firstFrames === null ? exact : null, [first]);
  const firstState = firstFrames === null ? firstSeries.stateOf(first) : null;
  const frames = useMemo(() => {
    const known = firstFrames ?? (firstState?.status === 'ready' ? firstState.series.frames : NO_FRAMES);
    if (pinned === null || known.some((frame) => frame.id === pinned.scan.id)) return known;
    // The scan the caller chose is always one of the scans to pick, even when the range holds more than the server returns.
    return [...known, { id: pinned.scan.id, time: pinned.scan.time, status: pinned.scan.status }].sort(byTime);
  }, [firstFrames, firstState, pinned]);

  const sheetTooFar =
    pinned !== null &&
    tolerance !== null &&
    Math.abs(Date.parse(pinned.scan.time) - Date.parse(pinned.other.time)) > tolerance * 1000;
  const kind: CompareKind = (() => {
    const wanted = edits.kind ?? 'panels';
    return wanted === 'contactSheet' && sheetTooFar ? 'panels' : wanted;
  })();

  const secondDefault: LineRef | null = (() => {
    const wanted = pinned?.other.line ?? inputs.second;
    const found = wanted === null ? undefined : others.find((line) => sameLine(line, wanted));
    return found ?? others[0] ?? null;
  })();
  const second = edits.second === undefined ? secondDefault : (others.find((line) => lineKey(line) === edits.second) ?? secondDefault);
  const extraKeys = edits.extras ?? (secondDefault === null ? [] : [lineKey(secondDefault)]);
  const extras = others.filter((line) => extraKeys.includes(lineKey(line)));

  // Which lines are read: the ones the kind compares, and every line for the contact sheet, which lists what each has.
  const wanted = kind === 'contactSheet' ? others : kind === 'transition' ? (second === null ? [] : [second]) : extras;
  const window = useMemo(
    () => (tolerance === null ? null : matchRange(from, to, tolerance)),
    [from, to, tolerance],
  );
  const lineSeries = useLineSeries(api, satellite, window, wanted);

  const setKind = useCallback((value: CompareKind) => {
    patch({ kind: value });
  }, [patch]);
  const setExtra = useCallback(
    (line: LineRef, on: boolean) => {
      setEdits((previous) => {
        const base = previous.extras ?? (secondDefault === null ? [] : [lineKey(secondDefault)]);
        const key = lineKey(line);
        const next = on ? [...base.filter((candidate) => candidate !== key), key] : base.filter((candidate) => candidate !== key);
        return { ...previous, extras: next };
      });
    },
    [secondDefault],
  );
  const setLabel = useCallback((line: LineRef, text: string) => {
    setEdits((previous) => ({ ...previous, labels: { ...previous.labels, [lineKey(line)]: text } }));
  }, []);

  const handlers = useMemo(
    () => ({
      setLayout: (layout: string) => {
        patch({ layout });
      },
      setSecond: (line: LineRef) => {
        patch({ second: lineKey(line) });
      },
      setFormat: (format: AnimationExportFormat) => {
        patch({ format });
      },
      setSheetFormat: (sheetFormat: SheetFormat) => {
        patch({ sheetFormat });
      },
      setSide: (side: string) => {
        patch({ side });
      },
      setSpeed: (speed: string) => {
        patch({ speed });
      },
      setPause: (pause: string) => {
        patch({ pause });
      },
      setStyle: (style: string) => {
        patch({ style });
      },
      setHold: (hold: string) => {
        patch({ hold });
      },
      setChange: (change: string) => {
        patch({ change });
      },
      setScan: (scan: string) => {
        patch({ scan });
      },
    }),
    [patch],
  );

  const { reload: reloadLine } = lineSeries;
  const { reload: reloadFirst } = firstSeries;
  const reload = useCallback(
    (line: LineRef) => {
      if (sameLine(line, first)) reloadFirst(line);
      else reloadLine(line);
    },
    [first, reloadFirst, reloadLine],
  );

  const derived = useMemo<CompareDerived | null>(() => {
    if (caps === null || tolerance === null) return null;
    const { composition, limits, mp4 } = caps;
    const layoutId = composition.layouts.some((candidate) => candidate.id === edits.layout)
      ? (edits.layout ?? '')
      : (composition.layouts[0]?.id ?? 'side');
    const capacity = composition.layouts.find((candidate) => candidate.id === layoutId)?.panels ?? 2;
    const mp4Available = mp4.state === 'available';
    const format: AnimationExportFormat = edits.format ?? (caps.gif || !mp4Available ? 'gif' : 'mp4');
    const sheetFormat: SheetFormat =
      edits.sheetFormat ?? (composition.sheetFormats.includes('png') ? 'png' : composition.sheetFormats[0] === 'jpeg' ? 'jpeg' : 'png');
    const style =
      edits.style !== undefined && composition.transitionStyles.includes(edits.style)
        ? edits.style
        : (composition.transitionStyles.includes('crossfade') ? 'crossfade' : (composition.transitionStyles[0] ?? 'crossfade'));
    const side = edits.side ?? String(clampTo(DEFAULT_COMPOSITION_SIDE, composition.maxSide));
    const speed = edits.speed ?? String(clampTo(inputs.fps, limits.fps));
    const pause = edits.pause ?? String(clampTo(inputs.dwellMs, limits.dwellLastMs) / 1000);
    const hold = edits.hold ?? String(composition.defaultHoldMs / 1000);
    const change = edits.change ?? String(composition.defaultTransitionMs / 1000);
    const parsed = {
      maxSide: parseWhole(side, composition.maxSide),
      fps: parseWhole(speed, limits.fps),
      dwellLastMs: parseSeconds(pause, limits.dwellLastMs),
      holdMs: parseSeconds(hold, composition.holdMs),
      transitionMs: parseSeconds(change, composition.transitionMs),
    };

    const matchingOf = (line: LineRef): LineMatching => {
      const state = lineSeries.stateOf(line);
      const match = state?.status === 'ready' ? matchLine(frames, state.series.frames, tolerance) : null;
      return { line, state, match, truncated: state?.status === 'ready' && state.series.truncated };
    };
    const matchedLines = kind === 'contactSheet' ? [] : kind === 'transition' ? (second === null ? [] : [second]) : extras;
    const matchings = matchedLines.map(matchingOf);

    // The scan the preview and the contact sheet are of: the one picked, else the newest for a sheet, else the first one every line has.
    const picked = edits.scan === undefined ? -1 : frames.findIndex((frame) => frame.id === edits.scan);
    let scanIndex = picked;
    if (scanIndex < 0) {
      if (kind === 'contactSheet') {
        const pinnedAt = pinned === null ? -1 : frames.findIndex((frame) => frame.id === pinned.scan.id);
        scanIndex = pinnedAt >= 0 ? pinnedAt : frames.length - 1;
      } else {
        const all = frames.findIndex((_, at) => matchings.every((entry) => entry.match === null || entry.match.frames[at] !== null));
        scanIndex = all >= 0 ? all : 0;
      }
    }
    const scan = frames[scanIndex] ?? null;

    const renditionOf = (line: LineRef): Rendition => {
      if (scan === null) return { status: 'none' };
      const scanTime = Date.parse(scan.time);
      if (pinned !== null && scan.id === pinned.scan.id && sameLine(line, pinned.other.line)) {
        const distance = Math.abs(Date.parse(pinned.other.time) - scanTime) / 1000;
        if (distance <= tolerance) {
          return { status: 'ready', id: pinned.other.id, time: pinned.other.time, distanceSeconds: Math.round(distance) };
        }
      }
      const state = lineSeries.stateOf(line);
      if (state === null || state.status === 'loading') return { status: 'loading' };
      if (state.status === 'error') return { status: 'error' };
      const found = closestFrame(state.series.frames, scanTime, tolerance);
      if (found === null) return { status: 'none' };
      return {
        status: 'ready',
        id: found.id,
        time: found.time,
        distanceSeconds: Math.round(Math.abs(Date.parse(found.time) - scanTime) / 1000),
      };
    };

    const labelOf = (line: LineRef) => edits.labels[lineKey(line)] ?? '';
    const labelTooLong = (line: LineRef) => utf8Length(labelOf(line).trim()) > MAX_LABEL_BYTES;

    // The pictures of the preview.
    const pictures: PreviewPicture[] = [];
    const add = (line: LineRef, id: string | null) => {
      pictures.push({ key: lineKey(line), line, id, label: labelOf(line).trim() });
    };
    const sheetLines: LineRef[] = [];
    if (kind === 'contactSheet') {
      add(first, scan?.id ?? null);
      for (const line of extras) {
        if (pictures.length >= composition.maxPanels) break;
        const rendition = renditionOf(line);
        if (rendition.status === 'ready') {
          add(line, rendition.id);
          sheetLines.push(line);
        }
      }
    } else if (kind === 'transition') {
      add(first, scan?.id ?? null);
      if (second !== null) add(second, matchingOf(second).match?.frames[scanIndex]?.id ?? null);
    } else {
      add(first, scan?.id ?? null);
      for (const line of extras) add(line, matchingOf(line).match?.frames[scanIndex]?.id ?? null);
    }

    // What stops the start, and the request when nothing does.
    const blockers: Blocker[] = [];
    const framesLoading = firstFrames === null && (firstState === null || firstState.status === 'loading');
    const framesError = firstFrames === null && firstState?.status === 'error' ? firstState.error : null;
    if (framesLoading) blockers.push({ code: 'loading' });
    if (others.length === 0) blockers.push({ code: 'noOtherLine' });
    if (!caps.gif && !mp4Available && kind !== 'contactSheet') blockers.push({ code: 'noFormat' });
    if (kind !== 'contactSheet' && !framesLoading && frames.length < MIN_ANIMATION_FRAMES) {
      blockers.push({ code: 'tooFewFrames', count: frames.length });
    }
    if (kind !== 'contactSheet' && (parsed.maxSide === null || parsed.fps === null)) blockers.push({ code: 'invalid' });
    if (kind === 'panels' && parsed.dwellLastMs === null) blockers.push({ code: 'invalid' });
    if (kind === 'transition' && (parsed.holdMs === null || parsed.transitionMs === null)) blockers.push({ code: 'invalid' });
    if (kind === 'contactSheet' && parsed.maxSide === null) blockers.push({ code: 'invalid' });
    const used = kind === 'contactSheet' ? [first, ...sheetLines] : kind === 'transition' ? [first, ...(second === null ? [] : [second])] : [first, ...extras];
    if (used.some(labelTooLong)) blockers.push({ code: 'label' });

    let transitionFrames: number | null = null;
    let request: AnimationCompositionRequest | null = null;
    const labelled = (line: LineRef): LabelledLine => ({ line, label: labelOf(line) });
    const range = windowOf({ from: toIso(from), to: toIso(to) }, frames);
    if (kind === 'panels') {
      if (extras.length < 1 || extras.length > capacity - 1 || (layoutId === 'side' && extras.length !== 1)) {
        if (others.length > 0) blockers.push({ code: 'layoutCount', count: extras.length, max: capacity - 1 });
      }
    } else if (kind === 'transition') {
      const match = second === null ? null : matchingOf(second).match;
      if (match !== null && match.matched === 0) blockers.push({ code: 'noMatch' });
      if (match !== null && parsed.fps !== null && parsed.holdMs !== null && parsed.transitionMs !== null) {
        transitionFrames = transitionFrameTotal(match.matched, parsed.holdMs, parsed.transitionMs, parsed.fps);
        if (transitionFrames > composition.maxOutputFrames) {
          blockers.push({ code: 'tooManyFrames', count: transitionFrames, max: composition.maxOutputFrames });
        }
      }
    } else {
      if (scan === null) blockers.push({ code: 'noScan' });
      const renditions = extras.map(renditionOf);
      if (renditions.some((rendition) => rendition.status === 'loading')) blockers.push({ code: 'sheetLoading' });
      if (sheetLines.length + 1 < MIN_SHEET_PICTURES) blockers.push({ code: 'sheetCount', count: sheetLines.length + 1 });
    }

    if (blockers.length === 0) {
      if (kind === 'panels') {
        request = buildPanelsRequest(
          satellite,
          range,
          [labelled(first), ...extras.map(labelled)],
          {
            layout: layoutId as CompositionLayout,
            fps: parsed.fps ?? 0,
            maxSide: parsed.maxSide ?? 0,
            format,
            dwellLastMs: parsed.dwellLastMs ?? 0,
          },
        );
      } else if (kind === 'transition' && second !== null) {
        request = buildTransitionRequest(satellite, range, [labelled(first), labelled(second)], {
          style: style as TransitionStyle,
          holdMs: parsed.holdMs ?? 0,
          transitionMs: parsed.transitionMs ?? 0,
          fps: parsed.fps ?? 0,
          maxSide: parsed.maxSide ?? 0,
          format,
        });
      } else if (kind === 'contactSheet') {
        request = buildContactSheetRequest(
          pictures.map((picture) => ({ id: picture.id ?? '', label: picture.label })),
          { maxSide: parsed.maxSide ?? 0, format: sheetFormat },
        );
      }
    }

    return {
      caps,
      others,
      frames,
      framesLoading,
      framesError,
      kind,
      sheetTooFar,
      layout: layoutId,
      capacity,
      extras,
      second,
      format,
      sheetFormat,
      side,
      speed,
      pause,
      style,
      hold,
      change,
      labels: edits.labels,
      labelTooLong,
      parsed,
      matchings,
      matchingOf,
      scan,
      scanIndex,
      renditionOf,
      pictures,
      blockers,
      request,
      transitionFrames,
    };
  }, [caps, tolerance, edits, inputs.fps, inputs.dwellMs, kind, sheetTooFar, others, second, extras, frames, firstFrames, firstState, lineSeries, pinned, from, to, satellite, first]);

  return { derived, setKind, setExtra, setLabel, reload, ...handlers };
}

function toIso(date: Date): string {
  return date.toISOString().replace(/\.\d{3}Z$/, 'Z');
}
