// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

import { useI18n } from '../i18n/useI18n';
import { SimpleIcon } from './icons';
import { useSimpleLayer } from './layerContext';

const FOCUSABLE = 'button:not([disabled]), input:not([disabled]), a[href]';

/**
 * A question over the page: at the bottom of a phone, in the middle of a wider screen. The focus starts at its title, stays
 * inside while it is open and returns to the control that opened it. Esc, the cross and a press outside close it.
 */
export function SimpleSheet({
  title,
  onClose,
  footer,
  children,
}: {
  readonly title: string;
  readonly onClose: () => void;
  readonly footer: ReactNode;
  readonly children: ReactNode;
}) {
  const { t } = useI18n();
  const { host, cover, uncover } = useSimpleLayer();
  const titleId = useId();
  const sheet = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    cover(opener);
    heading.current?.focus({ preventScroll: true });
    return () => {
      uncover();
    };
  }, [cover, uncover]);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === 'Escape') {
      event.stopPropagation();
      onClose();
      return;
    }
    if (event.key !== 'Tab' || sheet.current === null) return;
    const controls = [...sheet.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
    const first = controls[0];
    const last = controls.at(-1);
    const active = document.activeElement;
    if (event.shiftKey && (active === first || active === heading.current)) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && active === last) {
      event.preventDefault();
      first?.focus();
    }
  }

  if (host === null) return null;
  return createPortal(
    <div
      className="sm-overlay"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
      onKeyDown={onKeyDown}
    >
      <div ref={sheet} className="sm-sheet" role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <div className="sm-sheet-head">
          <h2 id={titleId} ref={heading} tabIndex={-1}>
            {title}
          </h2>
          <button type="button" className="sm-icon-btn" aria-label={t('common.close')} onClick={onClose}>
            <SimpleIcon name="close" />
          </button>
        </div>
        <div className="sm-sheet-body">{children}</div>
        <div className="sm-sheet-foot">{footer}</div>
      </div>
    </div>,
    host,
  );
}
