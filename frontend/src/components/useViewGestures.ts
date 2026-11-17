// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, type RefObject } from 'react';

import type { ViewController } from './useViewTransform';
import { wheelFactor } from './viewTransform';

/** Pointer movement, in CSS pixels, below which a press is still a press and not a drag. */
const DRAG_THRESHOLD = 2;
/** A swipe: at least this far (CSS pixels), within this time (ms), and mostly horizontal (task 225). */
export const SWIPE_DISTANCE = 60;
export const SWIPE_TIME = 500;
const SWIPE_RATIO = 2;
/** A tap is a short press that did not move; two taps close in time and place are a double tap. */
const TAP_TIME = 300;
const TAP_SLOP = 12;
const DOUBLE_TAP_TIME = 350;
const DOUBLE_TAP_DISTANCE = 40;

/** Previous and next image of a listing; `null` is "none". */
export interface SwipeNavigation {
  readonly previous: (() => void) | null;
  readonly next: (() => void) | null;
}

interface Press {
  readonly x: number;
  readonly y: number;
  readonly time: number;
  /** A second pointer joined, so this is a pinch and neither a swipe nor a tap. */
  multi: boolean;
}

interface Pending {
  factor: number;
  x: number;
  y: number;
  dx: number;
  dy: number;
  frame: number | null;
}

/** The point of an event, in CSS pixels from the centre of the element. */
function fromCentre(element: HTMLElement, clientX: number, clientY: number) {
  const box = element.getBoundingClientRect();
  return { x: clientX - box.left - box.width / 2, y: clientY - box.top - box.height / 2 };
}

/**
 * Mouse, touch and trackpad input of the viewer: the wheel (and the trackpad pinch) zooms about the
 * pointer, a drag pans, two touches pinch and pan together. The movement is gathered and applied once
 * per display frame, so a fast pointer on a large image costs one transform per frame. The element
 * must have `touch-action: none` so the browser does not take the gestures for scrolling.
 *
 * Touch and pen only (task 225): with the whole image in view, a quick horizontal swipe goes to the
 * previous or next image (`navigation`), and a double tap toggles between fit and 100 % centered on the
 * tap. A swipe never happens while zoomed in (the drag pans) and a vertical swipe is ignored.
 */
export function useViewGestures(
  stage: RefObject<HTMLElement | null>,
  view: ViewController | undefined,
  enabled: boolean,
  navigation?: SwipeNavigation,
): void {
  const zoomBy = view?.zoomBy;
  const panBy = view?.panBy;
  // The latest view and navigation, read by the handlers without registering them again at each change.
  const latest = useRef({ view, navigation });
  useEffect(() => {
    latest.current = { view, navigation };
  });

  useEffect(() => {
    const element = stage.current;
    if (!enabled || element === null || zoomBy === undefined || panBy === undefined) return undefined;
    const pending: Pending = { factor: 1, x: 0, y: 0, dx: 0, dy: 0, frame: null };
    const pointers = new Map<number, { x: number; y: number }>();
    let dragged = false;
    let press: Press | null = null;
    let lastTap: { x: number; y: number; time: number } | null = null;

    const flush = () => {
      pending.frame = null;
      const { dx, dy, factor, x, y } = pending;
      pending.dx = 0;
      pending.dy = 0;
      pending.factor = 1;
      if (dx !== 0 || dy !== 0) panBy(dx, dy);
      if (factor !== 1) zoomBy(factor, { x, y });
    };
    const schedule = () => {
      if (pending.frame !== null) return;
      if (typeof window.requestAnimationFrame === 'function') {
        pending.frame = window.requestAnimationFrame(flush);
      } else {
        flush();
      }
    };

    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const point = fromCentre(element, event.clientX, event.clientY);
      pending.factor *= wheelFactor(event.deltaY, event.deltaMode);
      pending.x = point.x;
      pending.y = point.y;
      schedule();
    };

    const spread = () => {
      const [a, b] = [...pointers.values()];
      if (a === undefined || b === undefined) return null;
      return { distance: Math.hypot(a.x - b.x, a.y - b.y), x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    };

    const onDown = (event: PointerEvent) => {
      if (event.pointerType === 'mouse' && event.button !== 0) return;
      if (event.target instanceof Element && event.target.closest('button, a, input, select, textarea') !== null) return;
      pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
      dragged = false;
      if (pointers.size === 1) press = { x: event.clientX, y: event.clientY, time: event.timeStamp, multi: false };
      else if (press !== null) press.multi = true;
      if (typeof element.setPointerCapture === 'function') {
        try {
          element.setPointerCapture(event.pointerId);
        } catch {
          // The pointer is gone already: nothing to capture.
        }
      }
      element.dataset['dragging'] = 'true';
    };

    const onMove = (event: PointerEvent) => {
      const previous = pointers.get(event.pointerId);
      if (previous === undefined) return;
      const before = spread();
      const next = { x: event.clientX, y: event.clientY };
      pointers.set(event.pointerId, next);
      if (pointers.size >= 2) {
        const after = spread();
        if (before !== null && after !== null && before.distance > 0) {
          const point = fromCentre(element, after.x, after.y);
          pending.factor *= after.distance / before.distance;
          pending.x = point.x;
          pending.y = point.y;
          pending.dx += after.x - before.x;
          pending.dy += after.y - before.y;
          dragged = true;
          schedule();
        }
        return;
      }
      const dx = next.x - previous.x;
      const dy = next.y - previous.y;
      if (!dragged && Math.hypot(dx, dy) < DRAG_THRESHOLD) return;
      dragged = true;
      pending.dx += dx;
      pending.dy += dy;
      schedule();
    };

    /** Swipe or double tap, from the press that has just ended (touch and pen only). */
    const recognize = (event: PointerEvent, ended: Press) => {
      const current = latest.current;
      const dx = event.clientX - ended.x;
      const dy = event.clientY - ended.y;
      const elapsed = event.timeStamp - ended.time;
      if (
        Math.abs(dx) >= SWIPE_DISTANCE &&
        Math.abs(dx) >= SWIPE_RATIO * Math.abs(dy) &&
        elapsed < SWIPE_TIME &&
        current.view?.atFit === true
      ) {
        lastTap = null;
        const go = dx < 0 ? current.navigation?.next : current.navigation?.previous;
        go?.();
        return;
      }
      if (elapsed >= TAP_TIME || Math.hypot(dx, dy) > TAP_SLOP || current.view === undefined) return;
      const previous = lastTap;
      if (
        previous !== null &&
        event.timeStamp - previous.time < DOUBLE_TAP_TIME &&
        Math.hypot(event.clientX - previous.x, event.clientY - previous.y) < DOUBLE_TAP_DISTANCE
      ) {
        lastTap = null;
        const target = current.view;
        if (!target.atFit) {
          target.fit();
          return;
        }
        // 100 % about the tap, then the tapped point to the centre of the area.
        const point = fromCentre(element, event.clientX, event.clientY);
        target.zoomBy(1 / target.view.scale, point);
        target.panBy(-point.x, -point.y);
        return;
      }
      lastTap = { x: event.clientX, y: event.clientY, time: event.timeStamp };
    };

    const onUp = (event: PointerEvent) => {
      const ended = press;
      if (pointers.has(event.pointerId) && pointers.size === 1) press = null;
      if (event.type === 'pointerup' && ended !== null && !ended.multi && event.pointerType !== 'mouse' && pointers.size === 1) {
        recognize(event, ended);
      }
      pointers.delete(event.pointerId);
      if (
        typeof element.releasePointerCapture === 'function' &&
        typeof element.hasPointerCapture === 'function' &&
        element.hasPointerCapture(event.pointerId)
      ) {
        element.releasePointerCapture(event.pointerId);
      }
      if (pointers.size === 0) delete element.dataset['dragging'];
    };

    element.addEventListener('wheel', onWheel, { passive: false });
    element.addEventListener('pointerdown', onDown);
    element.addEventListener('pointermove', onMove);
    element.addEventListener('pointerup', onUp);
    element.addEventListener('pointercancel', onUp);
    return () => {
      element.removeEventListener('wheel', onWheel);
      element.removeEventListener('pointerdown', onDown);
      element.removeEventListener('pointermove', onMove);
      element.removeEventListener('pointerup', onUp);
      element.removeEventListener('pointercancel', onUp);
      if (pending.frame !== null) window.cancelAnimationFrame(pending.frame);
      delete element.dataset['dragging'];
    };
  }, [stage, enabled, zoomBy, panBy]);
}
