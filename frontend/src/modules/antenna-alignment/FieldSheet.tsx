// SPDX-License-Identifier: GPL-3.0-or-later

import { X } from 'lucide-react';
import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from 'react';

import { Icon } from '../../components/Icon';

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), summary, [tabindex]:not([tabindex="-1"])';

interface FieldSheetProps {
  readonly open: boolean;
  readonly title: string;
  /** Accessible name of the close button, already translated. */
  readonly closeLabel: string;
  readonly onClose: () => void;
  readonly children: ReactNode;
}

/**
 * The bottom sheet of the full-screen field views (tasks 334 and 335). It lives inside the view, not in a portal, so
 * it shows in full screen too. Focus moves into it, stays inside, and returns to the button that opened it; the rest
 * of the view is inert while it is open; the close button, Esc and a tap on the dark area close it.
 */
export function FieldSheet(props: FieldSheetProps) {
  return props.open ? <OpenSheet {...props} /> : null;
}

function OpenSheet({ title, closeLabel, onClose, children }: FieldSheetProps) {
  const titleId = useId();
  const backdropRef = useRef<HTMLDivElement>(null);
  const sheetRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const backdrop = backdropRef.current;
    const siblings = [...(backdrop?.parentElement?.children ?? [])].filter(
      (element): element is HTMLElement => element instanceof HTMLElement && element !== backdrop && !element.inert,
    );
    for (const element of siblings) element.inert = true;
    const target = bodyRef.current?.querySelector<HTMLElement>(FOCUSABLE) ?? sheetRef.current;
    target?.focus();
    return () => {
      for (const element of siblings) element.inert = false;
      if (trigger !== null && document.contains(trigger)) trigger.focus();
    };
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape') {
      event.stopPropagation();
      onClose();
      return;
    }
    if (event.key !== 'Tab' || sheetRef.current === null) return;
    const focusable = [...sheetRef.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (first === undefined || last === undefined) {
      event.preventDefault();
    } else if (event.shiftKey && (document.activeElement === first || document.activeElement === sheetRef.current)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };

  return (
    <div
      ref={backdropRef}
      className="field-sheet-backdrop"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div ref={sheetRef} className="field-sheet" role="dialog" aria-modal="true" aria-labelledby={titleId} tabIndex={-1} onKeyDown={onKeyDown}>
        <div className="field-sheet-head">
          <h2 id={titleId} className="field-sheet-title">
            {title}
          </h2>
          <button type="button" className="field-view-icon" aria-label={closeLabel} title={closeLabel} onClick={onClose}>
            <Icon icon={X} />
          </button>
        </div>
        <div ref={bodyRef} className="field-sheet-body">
          {children}
        </div>
      </div>
    </div>
  );
}
