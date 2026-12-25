// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useId, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';

import { RANGE_SECONDS, type HistoryRange } from '../../api/metricsHistory';
import { useI18n } from '../../i18n/useI18n';
import type { ZoomWindow } from '../../shared/charts/HistoryChart';
import { DEFAULT_PAGE_RANGE } from '../../shared/widgets/pageSettings';
import type { PageSettings } from '../../shared/widgets/types';
import { risesOf } from './data/keyFigures';
import { useHistory, usePageData } from './data/PageData';
import { panelSeries } from './data/panelSeries';
import { clampWindow, MIN_WINDOW_S, zoomedBy } from './data/zoomWindow';
import { clockOf } from './widgets/imageText';

/** The range as moments: it ends at the last snapshot of the monitor, or where the history ends. */
export function useWhole(settings: PageSettings): { readonly whole: ZoomWindow | null; readonly range: HistoryRange } {
  const { monitor } = usePageData();
  const range = settings.range ?? DEFAULT_PAGE_RANGE;
  const end = monitor.status === 'ready' ? Math.floor(Date.parse(monitor.snapshot.time) / 1000) : null;
  return { whole: end === null ? null : [end - RANGE_SECONDS[range], end], range };
}

interface Drag {
  readonly mode: 'new' | 'pan' | 'from' | 'to';
  readonly x: number;
  readonly time: number;
  readonly start: ZoomWindow | null;
  readonly moved: boolean;
}

/** Steps between the times written under the line, minutes. */
const TICK_MINUTES = [5, 10, 15, 30, 60, 120, 240, 480, 1_440, 2_880];
/** Room each of those times takes, pixels. */
const TICK_WIDTH = 100;

/** The round moments (UTC) written under a line of `width` pixels. */
export function ticksOf([first, last]: ZoomWindow, width: number): readonly number[] {
  if (width <= 0) return [];
  const step = (TICK_MINUTES.find((minutes) => ((last - first) / (minutes * 60)) * TICK_WIDTH <= width) ?? 2_880) * 60;
  const ticks: number[] = [];
  for (let time = Math.ceil(first / step) * step; time <= last; time += step) ticks.push(time);
  return ticks;
}

/**
 * A measurement over the whole range of the page with the window every chart of the page shows (task 412, look of the approved mockups):
 * the SNR with a mark where the lock was lost in style A, the first series of the history in style C. Drag on it for a new window, drag the window to move it or its ends to resize it;
 * the arrows move it, plus and minus zoom and 0 shows the whole range.
 */
export function RangeBrush({
  settings,
  series = 'pipeline.snr_db',
  marks = 'pipeline.sync_losses',
  text,
  height = 78,
  top = 42,
  axis = false,
}: {
  readonly settings: PageSettings;
  /** The measurement drawn. */
  readonly series?: string;
  /** A counter whose every rise is marked; `null` for none. */
  readonly marks?: string | null;
  /** Written in the corner, already translated. */
  readonly text?: string;
  readonly height?: number;
  /** Room above the line, pixels. */
  readonly top?: number;
  /** Writes the times under the line, as in style C. */
  readonly axis?: boolean;
}) {
  const { t } = useI18n();
  const { zoom, setZoom } = usePageData();
  const { whole, range } = useWhole(settings);
  const history = useHistory(marks === null ? [series] : [series, marks], range);
  const textId = useId();
  const box = useRef<HTMLDivElement>(null);
  const windowRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [draft, setDraft] = useState<ZoomWindow | null>(null);
  useEffect(() => {
    const element = box.current;
    if (element === null) return undefined;
    setWidth(element.clientWidth);
    if (typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(() => {
      setWidth(element.clientWidth);
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  if (whole === null) return <div className="range-brush" style={{ height }} ref={box} />;
  const [first, last] = whole;
  const at = (time: number) => ((time - first) / (last - first)) * width;
  const shown = draft ?? zoom;
  const { times, values } = panelSeries(history.series.get(series));
  const present = values.filter((value): value is number => value !== null);
  const low = Math.min(...present);
  const span = Math.max(...present) - low || 1;
  let path = '';
  let open = false;
  values.forEach((value, index) => {
    const time = times[index] ?? 0;
    if (value === null || time < first) {
      open = false;
      return;
    }
    path += `${open ? 'L' : 'M'}${at(time).toFixed(1)} ${(height - 8 - ((value - low) / span) * (height - 8 - top)).toFixed(1)}`;
    open = true;
  });
  const losses = risesOf(marks === null ? undefined : history.series.get(marks)).filter((entry) => entry.time >= first);
  const day = last - first > 43_200;
  const moment = (time: number) => `${day ? `${new Date(time * 1000).toISOString().slice(5, 10)} ` : ''}${clockOf(time * 1000)}`;

  const timeOf = (event: PointerEvent<HTMLElement>) => {
    const rect = box.current?.getBoundingClientRect();
    if (rect === undefined || rect.width === 0) return last;
    return first + Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width)) * (last - first);
  };
  function onPointerDown(event: PointerEvent<HTMLDivElement>) {
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    const rect = windowRef.current?.getBoundingClientRect();
    const edge = event.pointerType === 'touch' ? 20 : 10;
    const inside = zoom !== null && rect !== undefined && event.clientX >= rect.left && event.clientX <= rect.right;
    const mode = !inside ? 'new' : event.clientX - rect.left < edge ? 'from' : rect.right - event.clientX < edge ? 'to' : 'pan';
    event.currentTarget.setPointerCapture(event.pointerId);
    setDrag({ mode, x: event.clientX, time: timeOf(event), start: zoom, moved: false });
  }
  function onPointerMove(event: PointerEvent<HTMLDivElement>) {
    if (drag === null || (!drag.moved && Math.abs(event.clientX - drag.x) < 4)) return;
    if (!drag.moved) setDrag({ ...drag, moved: true });
    const time = timeOf(event);
    const by = time - drag.time;
    const start = drag.start;
    if (drag.mode === 'new' || start === null) setDraft([Math.min(time, drag.time), Math.max(time, drag.time)]);
    else if (drag.mode === 'from') setDraft([Math.min(start[1] - MIN_WINDOW_S, Math.max(first, start[0] + by)), start[1]]);
    else if (drag.mode === 'to') setDraft([start[0], Math.max(start[0] + MIN_WINDOW_S, Math.min(last, start[1] + by))]);
    else {
      const length = start[1] - start[0];
      const from = Math.min(last - length, Math.max(first, start[0] + by));
      setDraft([from, from + length]);
    }
  }
  function onPointerEnd(cancelled: boolean) {
    if (!cancelled && drag?.moved === true && draft !== null) setZoom(clampWindow(draft[0], draft[1], [first, last]), range);
    setDrag(null);
    setDraft(null);
  }
  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const all: ZoomWindow = [first, last];
    if (event.key === '+' || event.key === '=') setZoom(zoomedBy(0.5, zoom, all), range);
    else if (event.key === '-') setZoom(zoomedBy(2, zoom, all), range);
    else if (event.key === '0') setZoom(null);
    else if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      if (zoom === null) setZoom(zoomedBy(0.5, null, all), range);
      else {
        const by = ((zoom[1] - zoom[0]) / 4) * (event.key === 'ArrowLeft' ? -1 : 1);
        setZoom(clampWindow(zoom[0] + by, zoom[1] + by, all), range);
      }
    } else return;
    event.preventDefault();
  }

  const brush = (
    <div
      className="range-brush"
      style={{ height }}
      ref={box}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={() => {
        onPointerEnd(false);
      }}
      onPointerCancel={() => {
        onPointerEnd(true);
      }}
      onDoubleClick={() => {
        setZoom(null);
      }}
    >
      {text !== undefined && <p>{text}</p>}
      <svg aria-hidden="true" focusable="false">
        <path d={path} className="overview-line" />
        {losses.map((entry) => (
          <path key={entry.time} d={`M${(at(entry.time) - 5).toFixed(1)} 25h10l-5 8z`} className="overview-loss" />
        ))}
      </svg>
      <div
        ref={windowRef}
        className="overview-window"
        data-full={shown === null || undefined}
        style={{ left: `${String(at(shown?.[0] ?? first))}px`, width: `${String(Math.max(14, at(shown?.[1] ?? last) - at(shown?.[0] ?? first)))}px` }}
        tabIndex={0}
        role="group"
        aria-label={t('mission.window')}
        aria-describedby={textId}
        aria-keyshortcuts="ArrowLeft ArrowRight + - 0"
        onKeyDown={onKeyDown}
      />
      <p id={textId} className="visually-hidden" role="status">
        {shown === null ? t('mission.wholeRange') : t('dashboardHeader.zoomed', { from: moment(shown[0]), to: moment(shown[1]) })}
        {losses.length > 0 && ` ${t('mission.lossMarks', { count: losses.length })}`}
      </p>
    </div>
  );
  if (!axis) return brush;
  return (
    <div className="range-axis">
      {brush}
      <p aria-hidden="true">
        {ticksOf([first, last], width)
          .filter((time) => at(time) > 24 && at(time) < width - 24)
          .map((time) => (
            <span key={time} style={{ left: `${at(time).toFixed(1)}px` }}>
              {last - first > 172_800 ? new Date(time * 1000).toISOString().slice(5, 10) : clockOf(time * 1000)}
            </span>
          ))}
      </p>
    </div>
  );
}
