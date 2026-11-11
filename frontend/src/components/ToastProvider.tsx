// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleCheck, Info, OctagonAlert, TriangleAlert, X, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { useI18n } from '../i18n/useI18n';
import { cx } from './cx';
import { Icon } from './Icon';
import { ToastContext, type ToastOptions, type ToastRole, type Toasts } from './toastContext';

/** Toasts shown at once; a new one beyond this pushes the oldest out. */
export const MAX_VISIBLE_TOASTS = 4;
/** Time before a toast other than an error goes away by itself, in milliseconds. */
export const TOAST_DURATION_MS = 6000;

const ICONS: Record<ToastRole, LucideIcon> = {
  info: Info,
  success: CircleCheck,
  attention: TriangleAlert,
  error: OctagonAlert,
};

interface ToastEntry extends ToastOptions {
  readonly id: number;
}

interface ToastProviderProps {
  readonly children: ReactNode;
  /** Automatic dismissal time; tests pass a different one. */
  readonly durationMs?: number | undefined;
}

function ToastItem({
  toast,
  durationMs,
  onDismiss,
}: {
  readonly toast: ToastEntry;
  readonly durationMs: number;
  readonly onDismiss: (id: number) => void;
}) {
  const { t } = useI18n();
  const [paused, setPaused] = useState(false);
  const { id, role } = toast;

  // An error stays until dismissed. The time stops while the pointer or the focus is on the toast.
  useEffect(() => {
    if (role === 'error' || paused) return;
    const timer = window.setTimeout(() => {
      onDismiss(id);
    }, durationMs);
    return () => {
      window.clearTimeout(timer);
    };
  }, [id, role, paused, durationMs, onDismiss]);

  return (
    <div
      className={cx('toast', role)}
      onPointerEnter={() => {
        setPaused(true);
      }}
      onPointerLeave={() => {
        setPaused(false);
      }}
      onFocus={() => {
        setPaused(true);
      }}
      onBlur={() => {
        setPaused(false);
      }}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.stopPropagation();
          onDismiss(id);
        }
      }}
    >
      <Icon icon={ICONS[role]} label={t(`toast.${role}`)} />
      <span className="toast-text">{toast.message}</span>
      <button
        type="button"
        className="toast-close"
        aria-label={t('toast.dismiss')}
        title={t('toast.dismiss')}
        onClick={() => {
          onDismiss(id);
        }}
      >
        <Icon icon={X} />
      </button>
    </div>
  );
}

/**
 * Stack of toasts in the bottom-right corner, with the provider that lets any screen show one.
 * Results are announced politely and errors assertively, and nothing takes focus.
 */
export function ToastProvider({ children, durationMs = TOAST_DURATION_MS }: ToastProviderProps) {
  const { t } = useI18n();
  const [toasts, setToasts] = useState<readonly ToastEntry[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => {
    setToasts((current) => current.filter((toast) => toast.id !== id));
  }, []);

  const notify = useCallback((options: ToastOptions) => {
    const id = nextId.current++;
    setToasts((current) => [...current, { ...options, id }].slice(-MAX_VISIBLE_TOASTS));
    return id;
  }, []);

  const value = useMemo<Toasts>(() => ({ notify, dismiss }), [notify, dismiss]);
  const results = toasts.filter((toast) => toast.role !== 'error');
  const errors = toasts.filter((toast) => toast.role === 'error');

  return (
    <ToastContext.Provider value={value}>
      {children}
      <section className="toast-stack" aria-label={t('toast.region')}>
        {/* The live regions are always in the page, so that a toast added later is announced. */}
        <div role="status" aria-live="polite" className="toast-group">
          {results.map((toast) => (
            <ToastItem key={toast.id} toast={toast} durationMs={durationMs} onDismiss={dismiss} />
          ))}
        </div>
        <div role="alert" aria-live="assertive" className="toast-group">
          {errors.map((toast) => (
            <ToastItem key={toast.id} toast={toast} durationMs={durationMs} onDismiss={dismiss} />
          ))}
        </div>
      </section>
    </ToastContext.Provider>
  );
}
