// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';

import { api } from '../api';
import { onSessionEnded } from '../api/sessionEvents';
import type { SessionUser, SignInRequest } from '../api/types';
import { ErrorBlock } from '../components/ErrorBlock';
import { LoadingIndicator } from '../components/LoadingIndicator';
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
    };

interface SessionProviderProps {
  readonly children: ReactNode;
  /** The API client; the shared one by default. Tests pass a simulated one. */
  readonly client?: SessionClient | undefined;
}

/**
 * Holds the session of the interface (task 116). It asks the server once, before anything else is
 * rendered, whether authentication is active and who is signed in. While authentication is active
 * and nobody is signed in it shows the sign-in screen INSTEAD of its children, so no module request
 * and no WebSocket connection starts before sign-in. A request refused with
 * `401 auth.not_authenticated` (reported by the shared client) ends the session and brings the
 * sign-in screen back. With authentication not active the children render as before.
 */
export function SessionProvider({ children, client = api }: SessionProviderProps) {
  const [state, setState] = useState<SessionState>({ status: 'loading' });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    client.getSession({ signal: controller.signal }).then(
      (session) => {
        if (controller.signal.aborted) return;
        setState({ status: 'ready', authenticationActive: session.authenticationActive, user: session.user, ended: false });
      },
      (error: unknown) => {
        if (!controller.signal.aborted) setState({ status: 'failed', error });
      },
    );
    return () => {
      controller.abort();
    };
  }, [client, attempt]);

  useEffect(
    () =>
      onSessionEnded(() => {
        setState((previous) => {
          if (previous.status !== 'ready') return previous;
          // Already on the sign-in screen: a late answer of the previous session changes nothing.
          if (previous.authenticationActive && previous.user === null) return previous;
          // The server asks for a session, so authentication is active even if it was not at start.
          return { status: 'ready', authenticationActive: true, user: null, ended: true };
        });
      }),
    [],
  );

  const signIn = useCallback(
    async (credentials: SignInRequest) => {
      const answer = await client.signIn(credentials);
      setState({ status: 'ready', authenticationActive: true, user: answer.user, ended: false });
    },
    [client],
  );

  const signOut = useCallback(async () => {
    await client.signOut();
    setState((previous) =>
      previous.status === 'ready' ? { ...previous, user: null, ended: false } : previous,
    );
  }, [client]);

  const retry = useCallback(() => {
    setState({ status: 'loading' });
    setAttempt((value) => value + 1);
  }, []);

  const value = useMemo<Session | null>(
    () =>
      state.status === 'ready'
        ? { authenticationActive: state.authenticationActive, user: state.user, ended: state.ended, signIn, signOut }
        : null,
    [state, signIn, signOut],
  );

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
  return (
    <SessionContext.Provider value={value}>
      {value.authenticationActive && value.user === null ? <SignInScreen /> : children}
    </SessionContext.Provider>
  );
}
