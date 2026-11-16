// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, type RefObject } from 'react';

import type { ViewController } from './useViewTransform';
import { wheelFactor } from './viewTransform';

/** Pointer movement, in CSS pixels, below which a press is still a press and not a drag. */
const DRAG_THRESHOLD = 2;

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
 */
export function useViewGestures(stage: RefObject<HTMLElement | null>, view: ViewController | undefined, enabled: boolean): void {
  const zoomBy = view?.zoomBy;
  const panBy = view?.panBy;

  useEffect(() => {
    const element = stage.current;
    if (!enabled || element === null || zoomBy === undefined || panBy === undefined) return undefined;
    const pending: Pending = { factor: 1, x: 0, y: 0, dx: 0, dy: 0, frame: null };
    const pointers = new Map<number, { x: number; y: number }>();
    let dragged = false;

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

    const onUp = (event: PointerEvent) => {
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
