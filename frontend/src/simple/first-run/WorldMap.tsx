// SPDX-License-Identifier: GPL-3.0-or-later

import { useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';

import { useI18n } from '../../i18n/useI18n';
import type { Place } from '../settings/stationDocument';
import world from './world.webp';

/** Shown before there is a place: South America. */
const START: Place = { latitude: -14, longitude: -52 };
const START_ZOOM = 3.2;
const MIN_ZOOM = 1;
const MAX_ZOOM = 12;
/** Signs, not words: the buttons have their names in the catalog. */
const ZOOM_IN = '+';
const ZOOM_OUT = '−';
/** A press that moves more than this drags the map. */
const DRAG_PX = 6;
const ARROWS: Readonly<Record<string, readonly [north: number, east: number]>> = {
  ArrowLeft: [0, -1],
  ArrowRight: [0, 1],
  ArrowUp: [1, 0],
  ArrowDown: [-1, 0],
};

/** The poles are left out: no satellite that stays at one place in the sky is seen there. */
export function placeAt(latitude: number, longitude: number): Place {
  const round = (value: number) => Math.round(value * 1e3) / 1e3;
  return { latitude: round(Math.max(-80, Math.min(80, latitude))), longitude: round(((((longitude + 180) % 360) + 360) % 360) - 180) };
}

/** Where the picture of the world (twice as wide as it is high) sits behind the window: it always covers it. */
export function mapGeometry(width: number, height: number, center: Place, zoom: number) {
  const cover = Math.max(width, height * 2);
  const mapWidth = Math.max(cover * zoom * (width < 500 ? 1 : 0.62), cover);
  const mapHeight = mapWidth / 2;
  const clamp = (value: number, lowest: number) => Math.min(0, Math.max(lowest, value));
  return {
    mapWidth,
    mapHeight,
    left: clamp(width / 2 - ((center.longitude + 180) / 360) * mapWidth, width - mapWidth),
    top: clamp(height / 2 - ((90 - center.latitude) / 180) * mapHeight, height - mapHeight),
  };
}

/** A map of the world shipped with the program: a press marks the place, a drag moves the map, the arrow keys move the mark. */
export function WorldMap({ place, onPick }: { readonly place: Place | null; readonly onPick: (place: Place) => void }) {
  const { t } = useI18n();
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [center, setCenter] = useState<Place>(place ?? START);
  const [zoom, setZoom] = useState(START_ZOOM);
  const [shown, setShown] = useState(place);
  const drag = useRef<{ x: number; y: number; center: Place; moved: boolean } | null>(null);
  // A place that came from the search or from the device: the map goes there.
  if (shown !== place) {
    setShown(place);
    if (place !== null) setCenter(place);
  }

  useLayoutEffect(() => {
    const element = box.current;
    if (element === null) return undefined;
    const measure = () => {
      setSize({ width: element.clientWidth, height: element.clientHeight });
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  const { mapWidth, mapHeight, left, top } = mapGeometry(size.width, size.height, center, zoom);

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.target instanceof Element && event.target.closest('button') !== null) return;
    drag.current = { x: event.clientX, y: event.clientY, center, moved: false };
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const start = drag.current;
    if (start === null) return;
    const right = event.clientX - start.x;
    const down = event.clientY - start.y;
    if (Math.hypot(right, down) > DRAG_PX) start.moved = true;
    if (!start.moved) return;
    setCenter({
      longitude: Math.max(-180, Math.min(180, start.center.longitude - (right / mapWidth) * 360)),
      latitude: Math.max(-90, Math.min(90, start.center.latitude + (down / mapHeight) * 180)),
    });
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    const start = drag.current;
    drag.current = null;
    if (start === null || start.moved || mapWidth === 0) return;
    const bounds = event.currentTarget.getBoundingClientRect();
    onPick(placeAt(90 - ((event.clientY - bounds.top - top) / mapHeight) * 180, ((event.clientX - bounds.left - left) / mapWidth) * 360 - 180));
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.target === event.currentTarget ? ARROWS[event.key] : undefined;
    if (step === undefined) return;
    event.preventDefault();
    const from = place ?? center;
    onPick(placeAt(from.latitude + step[0], from.longitude + step[1]));
  };
  const zoomBy = (factor: number) => () => {
    setZoom((value) => Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, value * factor)));
  };

  return (
    <div
      ref={box}
      className="sm-map"
      role="application"
      tabIndex={0}
      aria-label={t('simpleApp.place.map')}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={() => {
        drag.current = null;
      }}
      onKeyDown={onKeyDown}
    >
      <img src={world} alt="" draggable={false} style={{ width: mapWidth, height: mapHeight, left, top }} />
      {place !== null && (
        <svg
          className="sm-map-pin"
          viewBox="0 0 24 24"
          aria-hidden="true"
          style={{ left: left + ((place.longitude + 180) / 360) * mapWidth, top: top + ((90 - place.latitude) / 180) * mapHeight }}
        >
          <path d="M12 21.5s7-6.6 7-12a7 7 0 0 0-14 0c0 5.4 7 12 7 12z" />
          <circle cx="12" cy="9.5" r="2.6" />
        </svg>
      )}
      <div className="sm-map-zoom">
        <button type="button" aria-label={t('simpleApp.place.zoomIn')} onClick={zoomBy(1.6)}>
          {ZOOM_IN}
        </button>
        <button type="button" aria-label={t('simpleApp.place.zoomOut')} onClick={zoomBy(0.625)}>
          {ZOOM_OUT}
        </button>
      </div>
      <span className="sm-map-hint">{t(place === null ? 'simpleApp.place.tapFirst' : 'simpleApp.place.tapAgain')}</span>
    </div>
  );
}
