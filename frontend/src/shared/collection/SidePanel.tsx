// SPDX-License-Identifier: GPL-3.0-or-later

import { X } from 'lucide-react';
import { useEffect, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

import { Icon } from '../../components/Icon';

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

interface SidePanelProps {
  /** Accessible name of the dialog: the name of the item. */
  readonly label: string;
  /** Accessible name of the close button, already translated. */
  readonly closeLabel: string;
  /** Asked by the close button, Escape and a click on the dimmed backdrop; the caller may hold it (unsaved edits). */
  readonly onClose: () => void;
  readonly children: ReactNode;
}

/**
 * The side panel of *table-panel* (docs/frontend/layout-styles.md#the-four-styles): a dialog of at most 620 px
 * over the right side with a dimmed backdrop. It follows the focus rules of `Modal` (focus moves in, stays
 * inside, the rest of the page is inert) and, unlike it, closes with Escape and a click on the backdrop; the
 * unsaved-changes prompt of the screen runs when the close leaves the item. The caller returns the focus to the
 * row, since the panel closes by the address.
 */
export function SidePanel({ label, closeLabel, onClose, children }: SidePanelProps) {
  const backdropRef = useRef<HTMLDivElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const backdrop = backdropRef.current;
    const dialog = dialogRef.current;
    const madeInert = [...document.body.children].filter(
      (element): element is HTMLElement => element instanceof HTMLElement && element !== backdrop && !element.inert,
    );
    for (const element of madeInert) element.inert = true;
    (dialog?.querySelector<HTMLElement>('[data-autofocus]') ?? dialog?.querySelector<HTMLElement>(FOCUSABLE) ?? dialog)?.focus();
    return () => {
      for (const element of madeInert) element.inert = false;
    };
  }, []);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === 'Escape') {
      event.stopPropagation();
      onClose();
      return;
    }
    if (event.key !== 'Tab' || dialogRef.current === null) return;
    const focusable = [...dialogRef.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (first === undefined || last === undefined) {
      event.preventDefault();
      return;
    }
    if (event.shiftKey && (document.activeElement === first || document.activeElement === dialogRef.current)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  }

  return createPortal(
    <div
      ref={backdropRef}
      className="side-panel-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div ref={dialogRef} className="side-panel" role="dialog" aria-modal="true" aria-label={label} tabIndex={-1} onKeyDown={onKeyDown}>
        <button type="button" className="side-panel-close" aria-label={closeLabel} title={closeLabel} onClick={onClose}>
          <Icon icon={X} />
        </button>
        <div className="side-panel-body">{children}</div>
      </div>
    </div>,
    document.body,
  );
}
