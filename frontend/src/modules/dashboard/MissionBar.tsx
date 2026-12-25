// SPDX-License-Identifier: GPL-3.0-or-later

import { Play, RotateCcw, ZoomIn, ZoomOut } from 'lucide-react';
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';

import { RANGE_SECONDS, type HistoryRange } from '../../api/metricsHistory';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { PauseIcon } from '../../components/PauseIcon';
import { useI18n } from '../../i18n/useI18n';
import { valuesOf } from '../../shared/charts/historyModel';
import { usePageCommand } from '../../shared/pageCommands';
import type { ZoomWindow } from '../../shared/charts/HistoryChart';
import type { DashboardStyle } from '../../shared/preferences';
import { DEFAULT_PAGE_RANGE } from '../../shared/widgets/pageSettings';
import type { PageSettings } from '../../shared/widgets/types';
import { risesOf } from './data/keyFigures';
import { useHistory, usePageData } from './data/PageData';
import { clampWindow, MIN_WINDOW_S, zoomedBy } from './data/zoomWindow';
import { StyleChooser } from './StoryBar';
import { clockOf, useDayText } from './widgets/imageText';

/** The range as moments: it ends at the last snapshot of the monitor, or where the history ends. */
function useWhole(settings: PageSettings): { readonly whole: ZoomWindow | null; readonly range: HistoryRange } {
  const { monitor } = usePageData();
  const range = settings.range ?? DEFAULT_PAGE_RANGE;
  const end = monitor.status === 'ready' ? Math.floor(Date.parse(monitor.snapshot.time) / 1000) : null;
  return { whole: end === null ? null : [end - RANGE_SECONDS[range], end], range };
}

/** The moment of the figures, and the choice of style, beside the title of the page. */
export function MissionTitle({ drawn }: { readonly drawn: DashboardStyle }) {
  const { t } = useI18n();
  const day = useDayText();
  const { monitor } = usePageData();
  const time = monitor.status === 'ready' ? monitor.snapshot.time : null;
  return (
    <>
      <h1>{t('modules.dashboard')}</h1>
      <p className="mission-stamp">{time === null ? '\u00a0' : t('mission.stamp', { day: day(time), year: new Date(time).getUTCFullYear().toString(), time: new Date(time).toISOString().slice(11, 19) })}</p>
      <StyleChooser drawn={drawn} />
    </>
  );
}

/** *Pause*, whether the figures are live, and the zoom that every chart of the page follows. */
export function MissionControls({ settings }: { readonly settings: PageSettings }) {
  const { t } = useI18n();
  const { monitor, paused, setPaused, zoom, setZoom } = usePageData();
  const { whole, range } = useWhole(settings);
  const lost = monitor.status === 'error' || (monitor.status === 'ready' && monitor.stale);
  usePageCommand('pause', () => {
    setPaused(!paused);
  });
  const zoomBy = (factor: number) => {
    if (whole !== null) setZoom(zoomedBy(factor, zoom, whole), range);
  };
  return (
    <>
      <Button
        className="widgets-pause"
        onClick={() => {
          setPaused(!paused);
        }}
      >
        <Icon icon={paused ? Play : PauseIcon} />
        {t(paused ? 'charts.resume' : 'charts.pause')}
      </Button>
      <span className="mission-live" role="status">
        <span className="live-dot" data-lost={lost || undefined} data-paused={paused || undefined} aria-hidden="true" />
        {t(paused ? 'mission.paused' : lost ? 'analytics.lost' : 'mission.live')}
      </span>
      <div className="mission-zoom" role="group" aria-label={t('mission.zoomLabel')}>
        {zoom !== null && (
          <Button
            onClick={() => {
              setZoom(null);
            }}
          >
            <Icon icon={RotateCcw} />
            {t('charts.zoom.reset')}
          </Button>
        )}
        <Button
          aria-label={t('charts.zoom.in')}
          title={t('charts.zoom.in')}
          disabled={whole === null || (zoom !== null && zoom[1] - zoom[0] <= MIN_WINDOW_S)}
          onClick={() => {
            zoomBy(0.5);
          }}
        >
          <Icon icon={ZoomIn} />
        </Button>
        <Button
          aria-label={t('charts.zoom.out')}
          title={t('charts.zoom.out')}
          disabled={zoom === null}
          onClick={() => {
            zoomBy(2);
          }}
        >
          <Icon icon={ZoomOut} />
        </Button>
      </div>
    </>
  );
}

const HEIGHT = 78;

interface Drag {
  readonly mode: 'new' | 'pan' | 'from' | 'to';
  readonly x: number;
  readonly time: number;
  readonly start: ZoomWindow | null;
  readonly moved: boolean;
}

/**
 * The overview line of style A (task 412, look of the approved mockup): the SNR over the whole range with a mark where the lock was
 * lost, and the window every chart of the page shows. Drag on it for a new window, drag the window to move it or its ends to resize it;
 * the arrows move it, plus and minus zoom and 0 shows the whole range.
 */
export function MissionOverview({ settings }: { readonly settings: PageSettings }) {
  const { t } = useI18n();
  const { zoom, setZoom } = usePageData();
  const { whole, range } = useWhole(settings);
  const history = useHistory(['pipeline.snr_db', 'pipeline.sync_losses'], range);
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

  if (whole === null) return <div className="mission-overview" ref={box} />;
  const [first, last] = whole;
  const at = (time: number) => ((time - first) / (last - first)) * width;
  const shown = draft ?? zoom;
  const { times, values } = valuesOf(history.series.get('pipeline.snr_db')?.points ?? []);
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
    path += `${open ? 'L' : 'M'}${at(time).toFixed(1)} ${(HEIGHT - 8 - ((value - low) / span) * (HEIGHT - 50)).toFixed(1)}`;
    open = true;
  });
  const losses = risesOf(history.series.get('pipeline.sync_losses')).filter((entry) => entry.time >= first);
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

  return (
    <div
      className="mission-overview"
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
      <p>{t('mission.overview')}</p>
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
        aria-describedby="mission-window-text"
        aria-keyshortcuts="ArrowLeft ArrowRight + - 0"
        onKeyDown={onKeyDown}
      />
      <p id="mission-window-text" className="visually-hidden" role="status">
        {shown === null ? t('mission.wholeRange') : t('dashboardHeader.zoomed', { from: moment(shown[0]), to: moment(shown[1]) })}
        {losses.length > 0 && ` ${t('mission.lossMarks', { count: losses.length })}`}
      </p>
    </div>
  );
}
