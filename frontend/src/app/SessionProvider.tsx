// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';

import { api } from '../api';
import { onSessionEnded } from '../api/sessionEvents';
import type { PasswordChangeRequest, SessionUser, SetupRequest, SetupState, SignInRequest } from '../api/types';
import { ErrorBlock } from '../components/ErrorBlock';
import { LoadingIndicator } from '../components/LoadingIndicator';
import { PasswordChangeScreen } from './PasswordChangeScreen';
import { PermissionsProvider } from './permissions';
import { enterPublicPage } from './publicEntry';
import { SessionContext, type Session, type SessionClient } from './session';
import { SignInScreen } from './SignInScreen';

type SessionState =
  | { readonly status: 'loading' }
  | { readonly status: 'failed'; readonly error: unknown }
  | {
      readonly status: 'ready';
      readonly authenticationActive: boolean;
      readonly user: SessionUser | null;
      readonly ended: boolean;
      /** The permission names of the session answer (task 117). */
      readonly permissions: readonly string[];
      /** The first-access flow while it is open (task 173). */
      readonly setup: SetupState | null;
      /**
       * The user whose session ended while the interface was open (task 118). Their page stays
       * mounted, hidden, until someone signs in: the same user gets it back as it was.
       */
      readonly kept: SessionUser | null;
      /** Changes when the page must start afresh (another user signed in). */
      readonly generation: number;
    };

interface SessionProviderProps {
  readonly children: ReactNode;
  /** The API client; the shared one by default. Tests pass a simulated one. */
  readonly client?: SessionClient | undefined;
  /** Sends a visitor to the public page; tests pass a simulated one. */
  readonly publicEntry?: typeof enterPublicPage | undefined;
}

/**
 * Holds the session of the interface (task 116). It asks the server once, before anything else is
 * rendered, whether authentication is active and who is signed in. While authentication is active
 * and nobody is signed in it shows the sign-in screen INSTEAD of its children, so no module request
 * and no WebSocket connection starts before sign-in. With authentication not active the children
 * render as before.
 *
 * When a request is refused with `401 auth.not_authenticated` while a user was signed in (the
 * session expired or was revoked, task 118), the sign-in screen comes back with a notice, and the
 * page in use stays mounted behind it, hidden and inert, with its unsaved forms. Signing in again as
 * the same user shows it as it was, at the same address; another user gets a fresh page, so nothing
 * of the previous user leaks. A sign-out chosen by the user ends the page as before.
 */
export function SessionProvider({ children, client = api, publicEntry = enterPublicPage }: SessionProviderProps) {
  const [state, setState] = useState<SessionState>({ status: 'loading' });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    // Asked anew each time: the page may be left while a request is answered.
    const gone = () => controller.signal.aborted;
    client.getSession({ signal: controller.signal }).then(
      async (session) => {
        if (controller.signal.aborted) return;
        // A visitor at the address of the station sees its public page first, when there is one.
        if (session.authenticationActive && session.user === null && (await publicEntry(controller.signal))) return;
        if (gone()) return;
        setState({
          status: 'ready',
          authenticationActive: session.authenticationActive,
          user: session.user,
          ended: false,
          permissions: session.permissions,
          setup: session.setup?.open === true ? session.setup : null,
          kept: null,
          generation: 0,
        });
      },
      (error: unknown) => {
        if (!controller.signal.aborted) setState({ status: 'failed', error });
      },
    );
    return () => {
      controller.abort();
    };
  }, [client, attempt, publicEntry]);

  useEffect(
    () =>
      onSessionEnded(() => {
        setState((previous) => {
          if (previous.status !== 'ready') return previous;
          // Already on the sign-in screen: a late answer of the previous session changes nothing.
          if (previous.authenticationActive && previous.user === null) return previous;
          // The server asks for a session, so authentication is active even if it was not at start.
          // The permissions stay as they were, so the kept page does not change behind the screen.
          return { ...previous, authenticationActive: true, user: null, ended: true, kept: previous.user };
        });
      }),
    [],
  );

  const signIn = useCallback(
    async (credentials: SignInRequest) => {
      const answer = await client.signIn(credentials);
      setState((previous) => {
        const kept = previous.status === 'ready' ? previous.kept : null;
        const generation = previous.status === 'ready' ? previous.generation : 0;
        const same = kept !== null && kept.name.toLowerCase() === answer.user.name.toLowerCase();
        return {
          status: 'ready',
          authenticationActive: true,
          user: answer.user,
          ended: false,
          permissions: answer.permissions,
          setup: null,
          kept: null,
          // Another user, or nobody kept: the page starts afresh.
          generation: same ? generation : generation + 1,
        };
      });
    },
    [client],
  );

  const setupAdministrator = useCallback(
    async (request: SetupRequest) => {
      const answer = await client.setupAdministrator(request);
      // The page in use stays: the same person goes on, now signed in as the new administrator.
      setState((previous) => ({
        status: 'ready',
        authenticationActive: true,
        user: answer.user,
        ended: false,
        permissions: answer.permissions,
        setup: null,
        kept: null,
        generation: previous.status === 'ready' ? previous.generation : 0,
      }));
    },
    [client],
  );

  const changePassword = useCallback(
    async (change: PasswordChangeRequest) => {
      await client.changePassword(change);
      // The server renewed the session and cleared the obligation.
      setState((previous) =>
        previous.status === 'ready' && previous.user !== null
          ? { ...previous, user: { ...previous.user, mustChangePassword: false } }
          : previous,
      );
    },
    [client],
  );

  const leave = useCallback(() => {
    setState((previous) =>
      previous.status === 'ready'
        ? { ...previous, user: null, ended: false, permissions: [], kept: null, generation: previous.generation + 1 }
        : previous,
    );
  }, []);

  const signOut = useCallback(async () => {
    await client.signOut();
    leave();
  }, [client, leave]);

  const signOutEverywhere = useCallback(async () => {
    await client.signOutEverywhere();
    leave();
  }, [client, leave]);

  const retry = useCallback(() => {
    setState({ status: 'loading' });
    setAttempt((value) => value + 1);
  }, []);

  const value = useMemo<Session | null>(
    () =>
      state.status === 'ready'
        ? {
            authenticationActive: state.authenticationActive,
            user: state.user,
            ended: state.ended,
            setup: state.setup,
            setupAdministrator,
            changePassword,
            signIn,
            signOut,
            signOutEverywhere,
          }
        : null,
    [state, signIn, signOut, signOutEverywhere, setupAdministrator, changePassword],
  );

  const permissions = state.status === 'ready' ? state.permissions : null;
  const granted = useMemo<ReadonlySet<string>>(() => new Set(permissions ?? []), [permissions]);

  if (state.status === 'loading') {
    return (
      <main className="session-screen">
        <LoadingIndicator />
      </main>
    );
  }
  if (state.status === 'failed' || value === null) {
    return (
      <main className="session-screen">
        <div className="session-panel">
          <ErrorBlock error={state.status === 'failed' ? state.error : null} onRetry={retry} />
        </div>
      </main>
    );
  }
  const signInNeeded = value.authenticationActive && value.user === null;
  const passwordChangeNeeded = value.user?.mustChangePassword === true;
  const keepPage = signInNeeded && state.kept !== null;
  return (
    <SessionContext.Provider value={value}>
      {signInNeeded && <SignInScreen />}
      {passwordChangeNeeded && <PasswordChangeScreen />}
      {((!signInNeeded && !passwordChangeNeeded) || keepPage) && (
        <div key={state.generation} className="session-page" hidden={keepPage} inert={keepPage}>
          <PermissionsProvider granted={granted}>{children}</PermissionsProvider>
        </div>
      )}
    </SessionContext.Provider>
  );
}
