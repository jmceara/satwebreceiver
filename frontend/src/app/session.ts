// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { ApiClient } from '../api/client';
import type { PasswordChangeRequest, SessionUser, SetupRequest, SetupState, SignInRequest } from '../api/types';

/** The part of the API client the session state uses; tests pass a simulated one. */
export type SessionClient = Pick<
  ApiClient,
  'getSession' | 'signIn' | 'signOut' | 'signOutEverywhere' | 'setupAdministrator' | 'changePassword'
>;

/** The session of the interface (task 116), published by `SessionProvider`. */
export interface Session {
  /** True once an enabled administrator exists: every request then needs a session. */
  readonly authenticationActive: boolean;
  /** The signed-in user; `null` without a session (always `null` while authentication is not active). */
  readonly user: SessionUser | null;
  /**
   * A request was refused for lack of a session while the interface was open: the session ended
   * (expired or revoked, task 118). The page in use is kept, hidden, until someone signs in.
   */
  readonly ended: boolean;
  /**
   * The first-access flow (task 173): open while no enabled administrator exists, with whether the
   * one-time setup code of the log is needed. `null` once an administrator exists.
   */
  readonly setup: SetupState | null;
  /**
   * Creates the first administrator and signs it in; authentication is active afterwards. Throws
   * the `ApiClientError` of a failure.
   */
  readonly setupAdministrator: (request: SetupRequest) => Promise<void>;
  /**
   * Changes the password of the signed-in user, who gives the current one. The server renews the
   * session; the user stays signed in. Throws the `ApiClientError` of a failure.
   */
  readonly changePassword: (change: PasswordChangeRequest) => Promise<void>;
  /** Signs in; on success the interface opens. Throws the `ApiClientError` of a failure. */
  readonly signIn: (credentials: SignInRequest) => Promise<void>;
  /** Ends the session on the server, then shows the sign-in screen. Throws the `ApiClientError` of a failure. */
  readonly signOut: () => Promise<void>;
  /** Ends every session of the user (task 118), then shows the sign-in screen. Throws like `signOut`. */
  readonly signOutEverywhere: () => Promise<void>;
}

export const SessionContext = createContext<Session | null>(null);

/** The session; `null` outside a `SessionProvider` (component tests that render the shell alone). */
export function useOptionalSession(): Session | null {
  return useContext(SessionContext);
}

/** The session, for components that only exist under a `SessionProvider` (the sign-in screen). */
export function useSession(): Session {
  const value = useContext(SessionContext);
  if (value === null) {
    throw new Error('useSession must be used inside a SessionProvider');
  }
  return value;
}
