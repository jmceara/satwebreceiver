// SPDX-License-Identifier: GPL-3.0-or-later

import { sameLayout } from './layout';
import type { DashboardLayout } from './types';

/** How many steps of undo an edit session keeps. */
export const HISTORY_LIMIT = 50;

/** One edit session: the layout when it began, the working copy, and the undo and redo steps. */
export interface EditSession {
  readonly base: DashboardLayout;
  readonly draft: DashboardLayout;
  readonly past: readonly DashboardLayout[];
  readonly future: readonly DashboardLayout[];
}

export function beginSession(base: DashboardLayout): EditSession {
  return { base, draft: base, past: [], future: [] };
}

/** A change to the working copy; an edit that changes nothing adds no step. */
export function applyEdit(session: EditSession, next: DashboardLayout): EditSession {
  if (sameLayout(session.draft, next)) return session;
  return { ...session, draft: next, past: [...session.past, session.draft].slice(-HISTORY_LIMIT), future: [] };
}

export function undo(session: EditSession): EditSession {
  const previous = session.past[session.past.length - 1];
  if (previous === undefined) return session;
  return { ...session, draft: previous, past: session.past.slice(0, -1), future: [session.draft, ...session.future] };
}

export function redo(session: EditSession): EditSession {
  const [next, ...rest] = session.future;
  if (next === undefined) return session;
  return { ...session, draft: next, past: [...session.past, session.draft].slice(-HISTORY_LIMIT), future: rest };
}

export function isDirty(session: EditSession): boolean {
  return !sameLayout(session.base, session.draft);
}
