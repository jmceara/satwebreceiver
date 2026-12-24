// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';

/**
 * A small panel beside the button that opened it (notices, account). It is not modal: a click outside, Esc or a link in it closes
 * it; Esc returns to the button.
 */
export function Popover({ anchor, label, onClose, children }: { readonly anchor: RefObject<HTMLElement | null>; readonly label: string; readonly onClose: () => void; readonly children: ReactNode }) {
  const panel = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<{ left: number; top?: number; bottom?: number }>({ left: 10, top: 10 });
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });

  useLayoutEffect(() => {
    const button = anchor.current?.getBoundingClientRect();
    if (button === undefined) return;
    const width = panel.current?.offsetWidth ?? 0;
    const left = Math.max(10, Math.min(window.innerWidth - width - 10, button.right - width));
    setPlace(button.top > window.innerHeight / 2 ? { left, bottom: window.innerHeight - button.top + 8 } : { left, top: button.bottom + 6 });
  }, [anchor]);

  useEffect(() => {
    panel.current?.focus();
    const outside = (event: PointerEvent) => {
      const target = event.target;
      if (target instanceof Node && panel.current?.contains(target) !== true && anchor.current?.contains(target) !== true) close.current();
    };
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      close.current();
      anchor.current?.focus();
    };
    document.addEventListener('pointerdown', outside);
    document.addEventListener('keydown', escape, true);
    return () => {
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('keydown', escape, true);
    };
  }, [anchor]);

  return createPortal(
    <div
      ref={panel}
      className="menu-popover"
      role="region"
      aria-label={label}
      tabIndex={-1}
      style={place}
      onClick={(event) => {
        if (event.target instanceof Element && event.target.closest('a') !== null) onClose();
      }}
    >
      {children}
    </div>,
    document.body,
  );
}
