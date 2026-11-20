// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The end of a session seen by a request: any request of the shared client that answers
 * `401 auth.not_authenticated` reports it here, and the session state of the interface listens.
 */
const listeners = new Set<() => void>();

/** Listens for the end of the session; returns the function that stops listening. */
export function onSessionEnded(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Reports that a request was refused for lack of a session. */
export function reportSessionEnded(): void {
  for (const listener of [...listeners]) listener();
}
