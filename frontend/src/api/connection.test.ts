// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { Session } from '../app/session';
import { connectionKey } from './connection';

function session(authenticationActive: boolean, user: Session['user']): Session {
  const unused = (): Promise<void> => Promise.resolve();
  return {
    authenticationActive,
    user,
    ended: false,
    setup: null,
    setupAdministrator: unused,
    changePassword: unused,
    signIn: unused,
    signOut: unused,
    signOutEverywhere: unused,
  };
}

describe('connectionKey (task 120)', () => {
  it('connects without a session only while authentication is not active', () => {
    expect(connectionKey(null)).toBe('open');
    expect(connectionKey(session(false, null))).toBe('open');
    expect(connectionKey(session(true, null))).toBeNull();
  });

  it('follows the signed-in user and waits for a due password change', () => {
    const admin = { name: 'admin', role: 'admin', mustChangePassword: false } as Session['user'];
    expect(connectionKey(session(true, admin))).toBe('user:admin');
    const due = { name: 'admin', role: 'admin', mustChangePassword: true } as Session['user'];
    expect(connectionKey(session(true, due))).toBeNull();
    const other = { name: 'viewer1', role: 'viewer', mustChangePassword: false } as Session['user'];
    expect(connectionKey(session(true, other))).not.toBe(connectionKey(session(true, admin)));
  });
});
