// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState, type PointerEvent } from 'react';

import type { SeriesFrame } from '../../api/types';
import { Badge } from '../../components/Badge';
import { useI18n } from '../../i18n/useI18n';
import type { FrameState } from './framePreloader';
import { isIncompleteStatus } from './playback';

/** The distance, in pixels, a finger or a pointer must move sideways for the gesture to be a swipe. */
export const SWIPE_THRESHOLD_PX = 40;

interface AnimationPlayerProps {
  readonly frame: SeriesFrame;
  /** The place of the frame in the series, from 1, and the number of frames. */
  readonly position: number;
  readonly count: number;
  readonly bitmap: ImageBitmap | null;
  readonly state: FrameState;
  /** A tap or a click: plays or pauses. */
  readonly onToggle: () => void;
  /** A swipe: the next frame (`1`) or the previous (`-1`). */
  readonly onStep: (delta: 1 | -1) => void;
}

interface Size {
  readonly width: number;
  readonly height: number;
}

/** Draws `bitmap` fitted inside a canvas of `canvas` device pixels, centered. */
export function drawFitted(context: CanvasRenderingContext2D, canvas: Size, bitmap: ImageBitmap | null): void {
  context.clearRect(0, 0, canvas.width, canvas.height);
  if (bitmap === null || bitmap.width === 0 || bitmap.height === 0) return;
  const scale = Math.min(canvas.width / bitmap.width, canvas.height / bitmap.height);
  const width = bitmap.width * scale;
  const height = bitmap.height * scale;
  context.drawImage(bitmap, (canvas.width - width) / 2, (canvas.height - height) / 2, width, height);
}

/**
 * The picture of the animation: a canvas as wide as its container (sharp on a high-density screen)
 * that draws the bitmap of the current frame fitted, with the UTC time of the frame over it and a mark
 * when the frame is incomplete. A frame that is not loaded says so instead of showing a picture. A
 * tap or a click plays or pauses; a sideways swipe of 40 pixels steps one frame.
 */
export function AnimationPlayer({ frame, position, count, bitmap, state, onToggle, onStep }: AnimationPlayerProps) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const stage = useRef<HTMLDivElement | null>(null);
  const canvas = useRef<HTMLCanvasElement | null>(null);
  const start = useRef<{ readonly x: number; readonly id: number } | null>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const [ratio, setRatio] = useState<number | null>(null);

  // The box keeps the proportion of the first picture, so nothing moves from frame to frame.
  if (bitmap !== null && ratio === null && bitmap.width > 0 && bitmap.height > 0) {
    setRatio(bitmap.width / bitmap.height);
  }

  useEffect(() => {
    const element = stage.current;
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

  useEffect(() => {
    const element = canvas.current;
    const context = element?.getContext('2d') ?? null;
    if (element === null || context === null) return;
    const density = window.devicePixelRatio > 0 ? window.devicePixelRatio : 1;
    const device = { width: Math.max(1, Math.round(size.width * density)), height: Math.max(1, Math.round(size.height * density)) };
    if (element.width !== device.width) element.width = device.width;
    if (element.height !== device.height) element.height = device.height;
    drawFitted(context, device, bitmap);
  }, [bitmap, size]);

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    start.current = { x: event.clientX, id: event.pointerId };
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    const began = start.current;
    start.current = null;
    if (began === null || began.id !== event.pointerId) return;
    const distance = event.clientX - began.x;
    if (Math.abs(distance) >= SWIPE_THRESHOLD_PX) onStep(distance < 0 ? 1 : -1);
    else onToggle();
  };

  const moment = new Date(frame.time);
  const when = formatDateTime(moment, 'utc');
  const incomplete = isIncompleteStatus(frame.status);
  return (
    <div
      ref={stage}
      className="animation-stage"
      style={ratio === null ? undefined : { aspectRatio: String(ratio) }}
      onPointerDown={onPointerDown}
      onPointerUp={onPointerUp}
      onPointerCancel={() => {
        start.current = null;
      }}
    >
      <canvas
        ref={canvas}
        className="animation-canvas"
        role="img"
        aria-label={t('imageAnimation.frameLabel', {
          position: formatNumber(position),
          total: formatNumber(count),
          time: when,
        })}
      />
      {bitmap === null && (
        <p className="animation-note" role="status">
          {state === 'missing' ? t('imageAnimation.frameMissing') : t('imageAnimation.frameLoading')}
        </p>
      )}
      <div className="animation-overlay">
        <time className="animation-time" dateTime={frame.time}>
          {when}
        </time>
        <span className="animation-counter">
          {formatNumber(position)} / {formatNumber(count)}
        </span>
        {incomplete && <Badge tone="attention">{t(`gallery.status.${frame.status}`)}</Badge>}
      </div>
    </div>
  );
}
