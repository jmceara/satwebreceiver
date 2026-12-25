// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, type RefObject } from 'react';

type Window = readonly [number, number];

/** Fingers closer than this share of the plot give no usable window. */
const MIN_SPREAD = 0.02;

/**
 * The window that keeps under each finger the moment it held when the pinch began. `start` and `now` are the places of
 * the two fingers as shares of the plot width; `null` when they are together or crossed.
 */
export function pinchWindow(window: Window, start: readonly [number, number], now: readonly [number, number]): Window | null {
  const spread = start[1] - start[0];
  const share = now[1] - now[0];
  if (Math.abs(spread) < MIN_SPREAD || share / spread <= 0 || Math.abs(share) < MIN_SPREAD) return null;
  const span = ((window[1] - window[0]) * spread) / share;
  const from = window[0] + start[0] * (window[1] - window[0]) - now[0] * span;
  return [from, from + span];
}

/**
 * Pinch on the plot of a chart (task 433): two touches zoom and move the window, applied once per display frame; one
 * touch is left to the page, which scrolls (`touch-action: pan-y` on the plot).
 */
export function usePlotPinch(host: RefObject<HTMLElement | null>, shown: Window | null, setWindow: (from: number, to: number) => void, enabled: boolean): void {
  const latest = useRef({ shown, setWindow });
  useEffect(() => {
    latest.current = { shown, setWindow };
  });
  useEffect(() => {
    const element = host.current;
    if (!enabled || element === null) return undefined;
    const pointers = new Map<number, number>();
    let begin: { readonly window: Window; readonly at: readonly [number, number] } | null = null;
    let frame: number | null = null;

    const places = (): readonly [number, number] | null => {
      const [a, b] = [...pointers.values()];
      const box = (element.querySelector('.u-over') ?? element).getBoundingClientRect();
      if (a === undefined || b === undefined || box.width <= 0) return null;
      return [(a - box.left) / box.width, (b - box.left) / box.width];
    };
    const apply = () => {
      frame = null;
      const now = places();
      if (begin === null || now === null) return;
      const window = pinchWindow(begin.window, begin.at, now);
      if (window !== null) latest.current.setWindow(window[0], window[1]);
    };
    const down = (event: PointerEvent) => {
      if (event.pointerType !== 'touch') return;
      pointers.set(event.pointerId, event.clientX);
      const at = pointers.size === 2 ? places() : null;
      begin = at === null || latest.current.shown === null ? null : { window: latest.current.shown, at };
    };
    const move = (event: PointerEvent) => {
      if (!pointers.has(event.pointerId)) return;
      pointers.set(event.pointerId, event.clientX);
      if (begin !== null) frame ??= requestAnimationFrame(apply);
    };
    const end = (event: PointerEvent) => {
      if (!pointers.has(event.pointerId)) return;
      // The last movement counts even when the finger leaves before the next frame.
      if (frame !== null) {
        cancelAnimationFrame(frame);
        apply();
      }
      pointers.delete(event.pointerId);
      begin = null;
    };
    element.addEventListener('pointerdown', down);
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', end);
    window.addEventListener('pointercancel', end);
    return () => {
      if (frame !== null) cancelAnimationFrame(frame);
      element.removeEventListener('pointerdown', down);
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', end);
      window.removeEventListener('pointercancel', end);
    };
  }, [host, enabled]);
}
