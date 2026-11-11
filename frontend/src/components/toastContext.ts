// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

/** Role of a toast: the stripe, the icon and the announcement follow it. */
export type ToastRole = 'info' | 'success' | 'attention' | 'error';

export interface ToastOptions {
  readonly role: ToastRole;
  /** Already translated: the result of the operator action. */
  readonly message: string;
}

export interface Toasts {
  /** Shows a toast and returns its id. Only for the result of an operator action. */
  readonly notify: (options: ToastOptions) => number;
  readonly dismiss: (id: number) => void;
}

export const ToastContext = createContext<Toasts | null>(null);

/** Shows the result of an operator action (docs/frontend/components.md#notifications). */
export function useToast(): Toasts {
  const value = useContext(ToastContext);
  if (value === null) {
    throw new Error('useToast must be used inside a ToastProvider');
  }
  return value;
}
