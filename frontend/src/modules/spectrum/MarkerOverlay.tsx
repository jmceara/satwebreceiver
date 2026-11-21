// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';

import { MARGINS, type FrequencyWindow } from '../../components/spectrumPlot';
import type { Marker, MarkerId, NamedMarker } from './markers';

const REFRESH_MS = 200;
const COARSE_STEP_BINS = 10;
/** Pixels the pointer must move before a press becomes a drag (a smaller move is a click). */
const DRAG_THRESHOLD_PX = 4;

/** A drag of the plot: the hertz the pointer moved by (positive to the right) and whether it ended. */
export type DragPhase = 'move' | 'end' | 'cancel';

interface MarkerOverlayProps {
  readonly markers: readonly Marker[];
  readonly named: readonly NamedMarker[];
  /** The frequency window the plot under the overlay shows now; read on a timer, so it may be a ref reader. */
  readonly getWindow: () => FrequencyWindow | null;
  /** Snaps a frequency to a bin of the latest frame. */
  readonly snap: (hertz: number) => number;
  readonly onPlace: (hertz: number) => void;
  readonly onMove: (id: MarkerId, hertz: number) => void;
  readonly onStep: (id: MarkerId, bins: number) => void;
  readonly onRemove: (id: MarkerId) => void;
  /** Dragging the plot (to retune or to move the zoomed view); without it a press is only a click. */
  readonly onDrag?: ((deltaHz: number, phase: DragPhase) => void) | undefined;
  /** The cursor over the area: `grab` when a drag does something. */
  readonly draggable?: boolean | undefined;
  readonly areaLabel: string;
  readonly markerLabel: (id: MarkerId, hertz: number) => string;
  readonly formatFrequency: (hertz: number) => string;
}

/**
 * Markers drawn over a plot (spectrum or waterfall) as DOM elements positioned in the plot area, so
 * both views share them and they stay keyboard-operable: a click on the area places or moves a
 * marker, a marker can be dragged, moved with the arrow keys (Shift for ten bins) and removed with
 * Delete. Dragging the area itself moves the plot (`onDrag`): the receiver is retuned, or the zoomed
 * view is moved. The plot area has the margins of the plots, so the frequency scales line up.
 */
export function MarkerOverlay({
  markers,
  named,
  getWindow,
  snap,
  onPlace,
  onMove,
  onStep,
  onRemove,
  onDrag,
  draggable = false,
  areaLabel,
  markerLabel,
  formatFrequency,
}: MarkerOverlayProps) {
  const [view, setView] = useState<FrequencyWindow | null>(null);
  useEffect(() => {
    const refresh = () => {
      const next = getWindow();
      setView((previous) =>
        previous?.startHz === next?.startHz && previous?.endHz === next?.endHz ? previous : next,
      );
    };
    refresh();
    const timer = setInterval(refresh, REFRESH_MS);
    return () => {
      clearInterval(timer);
    };
  }, [getWindow]);

  const frequencyAt = (element: HTMLElement, clientX: number): number | null => {
    if (view === null) return null;
    const box = element.getBoundingClientRect();
    if (box.width <= 0) return null;
    const fraction = Math.min(1, Math.max(0, (clientX - box.left) / box.width));
    return snap(view.startHz + fraction * (view.endHz - view.startHz));
  };
  const fractionOf = (hertz: number): number | null =>
    view === null ? null : (hertz - view.startHz) / (view.endHz - view.startHz);

  const onKey = (event: KeyboardEvent<HTMLElement>, id: MarkerId) => {
    const step = event.shiftKey ? COARSE_STEP_BINS : 1;
    if (event.key === 'ArrowLeft') onStep(id, -step);
    else if (event.key === 'ArrowRight') onStep(id, step);
    else if (event.key === 'Delete' || event.key === 'Backspace') onRemove(id);
    else return;
    event.preventDefault();
  };

  // The press on the area: a drag once it moved far enough, a click otherwise.
  const press = useRef<{ pointer: number; x: number; hertzPerPixel: number; dragging: boolean } | null>(null);
  const dragged = useRef(false);
  const deltaOf = (clientX: number) => {
    const start = press.current;
    return start === null ? 0 : (clientX - start.x) * start.hertzPerPixel;
  };

  return (
    <div
      className={draggable ? 'marker-area marker-area-draggable' : 'marker-area'}
      style={{ left: MARGINS.left, right: MARGINS.right, top: MARGINS.top, bottom: MARGINS.bottom }}
      title={areaLabel}
      data-testid="marker-area"
      onPointerDown={(event: PointerEvent<HTMLDivElement>) => {
        if (onDrag === undefined || event.target !== event.currentTarget || event.button !== 0 || view === null) return;
        const width = event.currentTarget.getBoundingClientRect().width;
        if (width <= 0) return;
        if (typeof event.currentTarget.setPointerCapture === 'function') event.currentTarget.setPointerCapture(event.pointerId);
        press.current = { pointer: event.pointerId, x: event.clientX, hertzPerPixel: (view.endHz - view.startHz) / width, dragging: false };
      }}
      onPointerMove={(event: PointerEvent<HTMLDivElement>) => {
        const start = press.current;
        if (start?.pointer !== event.pointerId || onDrag === undefined) return;
        if (!start.dragging && Math.abs(event.clientX - start.x) < DRAG_THRESHOLD_PX) return;
        start.dragging = true;
        onDrag(deltaOf(event.clientX), 'move');
      }}
      onPointerUp={(event: PointerEvent<HTMLDivElement>) => {
        const start = press.current;
        if (start?.pointer !== event.pointerId) return;
        press.current = null;
        if (start.dragging && onDrag !== undefined) {
          dragged.current = true;
          onDrag((event.clientX - start.x) * start.hertzPerPixel, 'end');
        }
      }}
      onPointerCancel={() => {
        const start = press.current;
        press.current = null;
        if (start?.dragging === true) onDrag?.(0, 'cancel');
      }}
      onClick={(event) => {
        if (dragged.current) {
          // The click that ends a drag places no marker.
          dragged.current = false;
          return;
        }
        if (event.target !== event.currentTarget) return;
        const hertz = frequencyAt(event.currentTarget, event.clientX);
        if (hertz !== null) onPlace(hertz);
      }}
    >
      {named.map((marker) => {
        const fraction = fractionOf(marker.frequencyHz);
        if (fraction === null || fraction < 0 || fraction > 1) return null;
        return (
          <div key={marker.name} className="marker marker-profile" style={{ left: `${String(fraction * 100)}%` }}>
            <span className="marker-tag">
              {marker.name} {formatFrequency(marker.frequencyHz)}
            </span>
          </div>
        );
      })}
      {markers.map((marker) => {
        const fraction = fractionOf(marker.frequencyHz);
        if (fraction === null || fraction < 0 || fraction > 1) return null;
        return (
          <div key={marker.id} className="marker" style={{ left: `${String(fraction * 100)}%` }}>
            <button
              type="button"
              className="marker-tag marker-handle"
              aria-label={markerLabel(marker.id, marker.frequencyHz)}
              onKeyDown={(event) => {
                onKey(event, marker.id);
              }}
              onPointerDown={(event: PointerEvent<HTMLButtonElement>) => {
                event.currentTarget.setPointerCapture(event.pointerId);
              }}
              onPointerMove={(event: PointerEvent<HTMLButtonElement>) => {
                if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
                const area = event.currentTarget.closest<HTMLElement>('.marker-area');
                const hertz = area === null ? null : frequencyAt(area, event.clientX);
                if (hertz !== null) onMove(marker.id, hertz);
              }}
            >
              {marker.id}
            </button>
          </div>
        );
      })}
    </div>
  );
}
