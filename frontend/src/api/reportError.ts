// SPDX-License-Identifier: GPL-3.0-or-later

import type { FrontendReport } from './types';

/** Reports sent in one window; the server accepts 20 a minute for the whole application. */
export const REPORT_LIMIT = 5;
/** Length of the window of `REPORT_LIMIT`. */
export const REPORT_WINDOW_MS = 60_000;
/** Longest text of a report, cut here so the server never has to refuse one. */
const MAX_MESSAGE = 500;
const MAX_COMPONENT = 60;
const MAX_DETAIL = 1_900;
const MAX_URL = 250;

export interface ErrorReporterOptions {
  /** Sends one report; a failure is dropped (the reporter never reports its own failures). */
  readonly send: (report: FrontendReport) => Promise<unknown>;
  readonly now?: () => number;
  /** The path of the current screen, without query or fragment. */
  readonly path?: () => string;
}

export interface ErrorReporter {
  /** Reports an unexpected failure of the interface; fire and forget. */
  readonly report: (error: unknown, component?: string) => void;
  /** Reports what the browser raises outside any handler; returns the way to stop. */
  readonly listen: (target: Pick<Window, 'addEventListener' | 'removeEventListener'>) => () => void;
}

function cut(text: string, max: number): string {
  return text.length <= max ? text : text.slice(0, max);
}

/** The message and the stack of whatever was thrown. */
export function describe(error: unknown): { readonly message: string; readonly detail: string | undefined } {
  if (error instanceof Error) {
    return { message: error.message === '' ? error.name : `${error.name}: ${error.message}`, detail: error.stack };
  }
  if (typeof error === 'string') return { message: error, detail: undefined };
  return { message: 'An unexpected value was thrown', detail: undefined };
}

/**
 * Sends the interface's own errors to the server, which writes them to the `Frontend` category.
 * At most `REPORT_LIMIT` per `REPORT_WINDOW_MS`, and the same message once per window: a render
 * loop does not flood the log or the network.
 */
export function createErrorReporter(options: ErrorReporterOptions): ErrorReporter {
  const now = options.now ?? Date.now;
  const path = options.path ?? (() => window.location.pathname);
  let windowStart = 0;
  let sent = 0;
  const seen = new Set<string>();

  function report(error: unknown, component?: string): void {
    const at = now();
    if (at - windowStart >= REPORT_WINDOW_MS) {
      windowStart = at;
      sent = 0;
      seen.clear();
    }
    const { message, detail } = describe(error);
    const text = cut(message.trim() === '' ? 'Unknown error' : message, MAX_MESSAGE);
    if (sent >= REPORT_LIMIT || seen.has(text)) return;
    sent += 1;
    seen.add(text);
    const body: FrontendReport = {
      level: 'error',
      message: text,
      component: component === undefined ? undefined : cut(component, MAX_COMPONENT),
      detail: detail === undefined ? undefined : cut(detail, MAX_DETAIL),
      url: cut(path(), MAX_URL),
    };
    // A failed report is dropped: reporting a failure to report would loop.
    options.send(body).catch(() => undefined);
  }

  function listen(target: Pick<Window, 'addEventListener' | 'removeEventListener'>): () => void {
    const onError = (event: Event) => {
      const failure = event as ErrorEvent;
      report(failure.error ?? failure.message, 'window');
    };
    const onRejection = (event: Event) => {
      report((event as PromiseRejectionEvent).reason, 'promise');
    };
    target.addEventListener('error', onError);
    target.addEventListener('unhandledrejection', onRejection);
    return () => {
      target.removeEventListener('error', onError);
      target.removeEventListener('unhandledrejection', onRejection);
    };
  }

  return { report, listen };
}

let installed: ErrorReporter | null = null;

/** Starts reporting the errors of the interface; called once by the application. */
export function installErrorReporting(
  send: ErrorReporterOptions['send'],
  target: Pick<Window, 'addEventListener' | 'removeEventListener'> = window,
): () => void {
  installed = createErrorReporter({ send });
  const stop = installed.listen(target);
  return () => {
    stop();
    installed = null;
  };
}

/** Reports a caught failure (the error boundary); nothing happens before `installErrorReporting`. */
export function reportInterfaceError(error: unknown, component: string): void {
  installed?.report(error, component);
}
