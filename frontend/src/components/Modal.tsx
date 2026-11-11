// SPDX-License-Identifier: GPL-3.0-or-later

import { X } from 'lucide-react';
import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

import { cx } from './cx';
import { Icon } from './Icon';

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

interface ModalProps {
  readonly open: boolean;
  readonly title: string;
  /** Accessible name of the close button, already translated. */
  readonly closeLabel: string;
  /** Called only by an explicit action (close button); never by Esc or a click outside. */
  readonly onClose: () => void;
  /** Buttons of the fixed footer. */
  readonly footer?: ReactNode;
  readonly size?: 'small' | 'large' | undefined;
  /** Raises the dialog above other modals (used by the confirmation dialog). */
  readonly confirmLayer?: boolean | undefined;
  readonly children: ReactNode;
}

/**
 * Modal dialog with a fixed header and footer and a scrollable body. Focus moves into it, stays
 * inside while it is open and returns to the trigger on close; the rest of the page is inert.
 * It deliberately ignores Esc and clicks on the backdrop so that edits are not lost.
 */
export function Modal(props: ModalProps) {
  return props.open ? <OpenModal {...props} /> : null;
}

function OpenModal({ title, closeLabel, onClose, footer, size, confirmLayer, children }: ModalProps) {
  const titleId = useId();
  const backdropRef = useRef<HTMLDivElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const backdrop = backdropRef.current;
    const dialog = dialogRef.current;
    // Everything else on the page becomes inert; only elements that were not inert are restored.
    const madeInert = [...document.body.children].filter(
      (element): element is HTMLElement =>
        element instanceof HTMLElement && element !== backdrop && !element.inert,
    );
    for (const element of madeInert) element.inert = true;

    const target =
      dialog?.querySelector<HTMLElement>('[data-autofocus]') ??
      bodyRef.current?.querySelector<HTMLElement>(FOCUSABLE) ??
      dialog?.querySelector<HTMLElement>(FOCUSABLE) ??
      dialog;
    target?.focus();

    return () => {
      for (const element of madeInert) element.inert = false;
      if (trigger !== null && document.contains(trigger)) trigger.focus();
    };
  }, []);

  // Keeps Tab and Shift+Tab inside the dialog.
  function trapFocus(event: KeyboardEvent<HTMLDivElement>) {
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
    <div ref={backdropRef} className={cx('modal-backdrop', confirmLayer === true && 'confirm-layer')}>
      <div
        ref={dialogRef}
        className={cx('modal', size !== undefined && `size-${size}`)}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        onKeyDown={trapFocus}
      >
        <div className="modal-header">
          <h2 className="modal-title" id={titleId}>
            {title}
          </h2>
          <button type="button" className="modal-close" aria-label={closeLabel} title={closeLabel} onClick={onClose}>
            <Icon icon={X} />
          </button>
        </div>
        <div className="modal-body" ref={bodyRef}>
          {children}
        </div>
        {footer !== undefined && <div className="modal-footer">{footer}</div>}
      </div>
    </div>,
    document.body,
  );
}
