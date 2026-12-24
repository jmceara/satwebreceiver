// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';

import type { PageRange } from './widgets/types';

/** What the command palette asks of the dashboard, which may not be on the screen yet. */
export type PageCommand =
  | { readonly kind: 'edit' }
  | { readonly kind: 'picker' }
  | { readonly kind: 'pause' }
  | { readonly kind: 'range'; readonly range: PageRange }
  | { readonly kind: 'metric'; readonly search: string };

/** A command nobody took in this time is forgotten: its page did not open, or its widget is not in the layout. */
const WAIT_MS = 10_000;

let waiting: { readonly command: PageCommand; readonly until: number } | null = null;
const listeners = new Set<() => void>();

export function sendPageCommand(command: PageCommand): void {
  waiting = { command, until: Date.now() + WAIT_MS };
  for (const listener of [...listeners]) listener();
}

/** Runs `handler` for each command of the kind, also for one sent just before the component appeared. */
export function usePageCommand<K extends PageCommand['kind']>(kind: K, handler: (command: Extract<PageCommand, { kind: K }>) => void): void {
  const current = useRef(handler);
  useEffect(() => {
    current.current = handler;
  });
  useEffect(() => {
    const take = () => {
      if (waiting === null || waiting.command.kind !== kind) return;
      const { command, until } = waiting;
      waiting = null;
      if (Date.now() <= until) current.current(command as Extract<PageCommand, { kind: K }>);
    };
    listeners.add(take);
    take();
    return () => {
      listeners.delete(take);
    };
  }, [kind]);
}
