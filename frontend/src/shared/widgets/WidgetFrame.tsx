// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp, EyeOff, GripVertical, MoveDiagonal2, Settings2, Trash2 } from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';

import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { cx } from '../../components/cx';
import { useI18n } from '../../i18n/useI18n';
import { HeadSlotsContext } from './headSlots';
import type { Place } from './types';

/** What edit mode does with one widget. */
export interface FrameActions {
  readonly onPointerDown: (event: PointerEvent<HTMLElement>, kind: 'move' | 'resize') => void;
  readonly onPointerMove: (event: PointerEvent<HTMLElement>) => void;
  readonly onPointerEnd: (event: PointerEvent<HTMLElement>, cancelled: boolean) => void;
  readonly onKeyDown: (event: KeyboardEvent<HTMLElement>, kind: 'move' | 'resize') => void;
  readonly onBlur: () => void;
  readonly onOrder: (delta: number) => void;
  readonly onOptions: () => void;
  readonly onHide: () => void;
  readonly onRemove: () => void;
}

/** The box of a widget: its title, and in edit mode the handle, the buttons and the resize corner. */
export function WidgetFrame({
  id,
  type,
  title,
  place,
  editing,
  active,
  hintId,
  actions,
  frame = 'titled',
  children,
}: {
  readonly id: string;
  readonly type: string;
  readonly title: string;
  readonly place: Place;
  readonly editing: boolean;
  /** A move or resize of this widget is in progress. */
  readonly active: boolean;
  readonly hintId: string;
  readonly actions: FrameActions | null;
  /** `bare`: the widget draws its own heading. */
  readonly frame?: 'titled' | 'bare';
  readonly children: ReactNode;
}) {
  const { t } = useI18n();
  const titleId = useId();
  const bodyRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const [scrolls, setScrolls] = useState(false);
  const [suffix, setSuffix] = useState<HTMLElement | null>(null);
  const [extras, setExtras] = useState<HTMLElement | null>(null);
  const slots = useMemo(() => ({ suffix, extras }), [suffix, extras]);

  // A box whose content is taller than it is scrolls, and a scrolling region must be reachable with the keyboard.
  useEffect(() => {
    const body = bodyRef.current;
    const content = contentRef.current;
    if (body === null || content === null || typeof ResizeObserver === 'undefined') return;
    const measure = () => {
      setScrolls(body.scrollHeight > body.clientHeight + 1 || body.scrollWidth > body.clientWidth + 1);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(body);
    observer.observe(content);
    measure();
    return () => {
      observer.disconnect();
    };
  }, []);
  const style: CSSProperties = {
    gridColumn: `${String(place.x + 1)} / span ${String(place.w)}`,
    gridRow: `${String(place.y + 1)} / span ${String(place.h)}`,
  };
  return (
    <article
      className={cx('widget', frame === 'bare' && 'bare', editing && 'editing', active && 'active')}
      style={style}
      aria-labelledby={titleId}
      data-widget-id={id}
      data-widget-type={type}
    >
      {editing && actions !== null && (
        <div className="widget-editrow">
          <button
            type="button"
            className="widget-handle"
            aria-label={t('widgets.frame.move', { title })}
            aria-describedby={hintId}
            data-handle={id}
            onPointerDown={(event) => {
              actions.onPointerDown(event, 'move');
            }}
            onPointerMove={actions.onPointerMove}
            onPointerUp={(event) => {
              actions.onPointerEnd(event, false);
            }}
            onPointerCancel={(event) => {
              actions.onPointerEnd(event, true);
            }}
            onKeyDown={(event) => {
              actions.onKeyDown(event, 'move');
            }}
            onBlur={actions.onBlur}
          >
            <Icon icon={GripVertical} />
          </button>
          <div className="widget-tools" role="group" aria-label={t('widgets.frame.controls', { title })}>
            <IconButton
              label={t('widgets.frame.earlier', { title })}
              onClick={() => {
                actions.onOrder(-1);
              }}
            >
              <Icon icon={ArrowUp} />
            </IconButton>
            <IconButton
              label={t('widgets.frame.later', { title })}
              onClick={() => {
                actions.onOrder(1);
              }}
            >
              <Icon icon={ArrowDown} />
            </IconButton>
            <IconButton label={t('widgets.frame.options', { title })} onClick={actions.onOptions}>
              <Icon icon={Settings2} />
            </IconButton>
            <IconButton label={t('widgets.frame.hide', { title })} onClick={actions.onHide}>
              <Icon icon={EyeOff} />
            </IconButton>
            <IconButton label={t('widgets.frame.remove', { title })} tone="danger" onClick={actions.onRemove}>
              <Icon icon={Trash2} />
            </IconButton>
          </div>
        </div>
      )}
      <header className={cx('widget-head', frame === 'bare' && 'visually-hidden')}>
        <h2 className="widget-title" id={titleId}>
          {title}
        </h2>
        <span className="widget-suffix" ref={setSuffix} />
        <div className="widget-extras" ref={setExtras} inert={editing} />
      </header>
      <div
        ref={bodyRef}
        className="widget-body"
        inert={editing}
        {...(scrolls && !editing ? { tabIndex: 0, role: 'group', 'aria-labelledby': titleId } : {})}
      >
        <div ref={contentRef} className="widget-content">
          <HeadSlotsContext.Provider value={slots}>{children}</HeadSlotsContext.Provider>
        </div>
      </div>
      {editing && actions !== null && (
        <button
          type="button"
          className="widget-resize"
          aria-label={t('widgets.frame.resize', { title })}
          aria-describedby={`${hintId}-resize`}
          data-resize={id}
          onPointerDown={(event) => {
            actions.onPointerDown(event, 'resize');
          }}
          onPointerMove={actions.onPointerMove}
          onPointerUp={(event) => {
            actions.onPointerEnd(event, false);
          }}
          onPointerCancel={(event) => {
            actions.onPointerEnd(event, true);
          }}
          onKeyDown={(event) => {
            actions.onKeyDown(event, 'resize');
          }}
          onBlur={actions.onBlur}
        >
          <Icon icon={MoveDiagonal2} />
        </button>
      )}
    </article>
  );
}
