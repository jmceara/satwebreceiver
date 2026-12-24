// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from 'react';

import { useI18n } from '../i18n/useI18n';
import {
  HANDLES,
  NO_GUIDES,
  clampRect,
  moveRect,
  nudgeRect,
  resizeRect,
  round,
  snapLinesFor,
  type Guides,
  type Handle,
  type Rect,
} from './watermarkGeometry';

interface WatermarkStageProps {
  /** The rectangle of the mark, as fractions of the image. */
  readonly rect: Rect;
  readonly onChange: (rect: Rect) => void;
  /** Width over height of the sample shown. */
  readonly aspect: number;
  /** The sample marked by the station, as an address; `null` while there is none. */
  readonly imageSrc: string | null;
  /** The safe margin of the placement, as a fraction of the shorter side. */
  readonly margin: number;
  /** Keep the shape of the rectangle when it is resized (Shift toggles it for one drag). */
  readonly lockShape: boolean;
  /** The server is drawing a new preview. */
  readonly busy: boolean;
}

interface Drag {
  readonly mode: 'move' | Handle;
  readonly start: Rect;
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

const roundRect = (rect: Rect): Rect =>
  clampRect({ x: round(rect.x), y: round(rect.y), width: round(rect.width), height: round(rect.height) });

const percent = (value: number) => String(Math.round(value * 1000) / 10);

/**
 * The stage of the watermark editor (task 396): the sample image, marked by the station, with the rectangle of the
 * mark over it. The rectangle is moved by dragging it and resized by its handles with a mouse, a finger or a pen (pointer
 * events with capture), and by keys: the arrows move it, Shift with the arrows resizes it, Ctrl or Command takes a larger
 * step. It snaps to the safe margin and to the centre, shows the guides it snapped to, and stays inside the image. It
 * reports fractions of the image, so the value is right at any size.
 */
export function WatermarkStage({ rect, onChange, aspect, imageSrc, margin, lockShape, busy }: WatermarkStageProps) {
  const { t } = useI18n();
  const helpId = useId();
  const stage = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  const [guides, setGuides] = useState<Guides>(NO_GUIDES);
  const [announcement, setAnnouncement] = useState('');
  const [dragging, setDragging] = useState(false);

  const lines = snapLinesFor(margin, aspect);
  const describe = (value: Rect) =>
    t('watermarkEditor.announce', {
      x: percent(value.x),
      y: percent(value.y),
      width: percent(value.width),
      height: percent(value.height),
    });

  const begin = (event: PointerEvent<HTMLElement>, mode: Drag['mode']) => {
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    const box = stage.current?.getBoundingClientRect();
    if (box === undefined || box.width === 0 || box.height === 0) return;
    event.preventDefault();
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { mode, start: rect, x: event.clientX, y: event.clientY, width: box.width, height: box.height };
    setDragging(true);
    stage.current?.querySelector<HTMLElement>('.wm-frame')?.focus({ preventScroll: true });
  };

  const move = (event: PointerEvent<HTMLElement>) => {
    const current = drag.current;
    if (current === null) return;
    const dx = (event.clientX - current.x) / current.width;
    const dy = (event.clientY - current.y) / current.height;
    const result =
      current.mode === 'move'
        ? moveRect(current.start, dx, dy, lines)
        : resizeRect(current.start, current.mode, dx, dy, { lock: lockShape !== event.shiftKey, lines });
    setGuides(result.guides);
    onChange(roundRect(result.rect));
  };

  const end = () => {
    if (drag.current === null) return;
    drag.current = null;
    setDragging(false);
    setGuides(NO_GUIDES);
    setAnnouncement(describe(rect));
  };

  const keyDown = (event: KeyboardEvent<HTMLElement>) => {
    const effect = nudgeRect(rect, event.key, { shift: event.shiftKey, large: event.ctrlKey || event.metaKey });
    if (effect === null) return;
    event.preventDefault();
    const next = roundRect(effect.rect);
    onChange(next);
    setAnnouncement(describe(next));
  };

  const style = {
    '--wm-aspect': String(aspect),
    '--wm-x': `${String(rect.x * 100)}%`,
    '--wm-y': `${String(rect.y * 100)}%`,
    '--wm-width': `${String(rect.width * 100)}%`,
    '--wm-height': `${String(rect.height * 100)}%`,
  } as CSSProperties;

  return (
    <div
      ref={stage}
      className="wm-stage"
      style={style}
      data-dragging={dragging ? 'true' : undefined}
      onPointerMove={move}
      onPointerUp={end}
      onPointerCancel={end}
    >
      {imageSrc === null ? (
        <div className="wm-stage-empty">{t('watermarkEditor.noPreview')}</div>
      ) : (
        <img className="wm-stage-image" src={imageSrc} alt={t('watermarkEditor.sampleAlt')} draggable={false} />
      )}
      {guides.x.map((line) => (
        <span key={`x${String(line)}`} className="wm-guide wm-guide-x" style={{ left: `${String(line * 100)}%` }} aria-hidden="true" />
      ))}
      {guides.y.map((line) => (
        <span key={`y${String(line)}`} className="wm-guide wm-guide-y" style={{ top: `${String(line * 100)}%` }} aria-hidden="true" />
      ))}
      <div
        className="wm-frame"
        role="group"
        tabIndex={0}
        aria-label={t('watermarkEditor.frame')}
        aria-roledescription={t('watermarkEditor.frameRole')}
        aria-describedby={helpId}
        onPointerDown={(event) => {
          begin(event, 'move');
        }}
        onKeyDown={keyDown}
        onBlur={() => {
          setAnnouncement('');
        }}
        onFocus={() => {
          setAnnouncement(describe(rect));
        }}
      >
        {HANDLES.map((handle) => (
          <span
            key={handle}
            className="wm-handle"
            data-handle={handle}
            aria-hidden="true"
            onPointerDown={(event) => {
              begin(event, handle);
            }}
          />
        ))}
      </div>
      {busy && (
        <span className="wm-busy" aria-hidden="true">
          {t('watermarkEditor.rendering')}
        </span>
      )}
      <p id={helpId} className="visually-hidden">
        {t('watermarkEditor.keyHelp')}
      </p>
      <p className="visually-hidden" role="status" aria-live="polite">
        {announcement}
      </p>
    </div>
  );
}
