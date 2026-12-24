// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { HISTORY_LIMIT, applyEdit, beginSession, isDirty, redo, undo } from './session';
import type { DashboardLayout } from './types';

const layout = (n: number): DashboardLayout => ({ pages: { main: { widgets: [], grids: { pc: [{ id: 'a', x: 0, y: n, w: 2, h: 2 }] } } } });

describe('the edit session', () => {
  it('undoes and redoes, and a new edit drops the redo steps', () => {
    let session = beginSession(layout(0));
    expect(isDirty(session)).toBe(false);
    session = applyEdit(session, layout(1));
    session = applyEdit(session, layout(2));
    expect(isDirty(session)).toBe(true);
    session = undo(session);
    expect(session.draft).toEqual(layout(1));
    session = redo(session);
    expect(session.draft).toEqual(layout(2));
    session = undo(undo(session));
    expect(isDirty(session)).toBe(false);
    session = applyEdit(session, layout(5));
    expect(session.future).toHaveLength(0);
    expect(redo(session)).toBe(session);
  });

  it('adds no step for an edit that changes nothing, and is not dirty after going back to the start', () => {
    const start = beginSession(layout(0));
    expect(applyEdit(start, layout(0))).toBe(start);
    expect(isDirty(undo(applyEdit(start, layout(3))))).toBe(false);
    expect(undo(start)).toBe(start);
  });

  it('keeps a bounded history', () => {
    let session = beginSession(layout(0));
    for (let n = 1; n <= HISTORY_LIMIT + 10; n += 1) session = applyEdit(session, layout(n));
    expect(session.past).toHaveLength(HISTORY_LIMIT);
  });
});
