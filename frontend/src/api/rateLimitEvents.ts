// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Requests refused by the rate limit of the server (task 121): any request of the shared client
 * that answers `429 api.rate_limited` reports the wait here, and the notice of the layout listens.
 */
const listeners = new Set<(retryAfterSeconds: number) => void>();

/** Listens for rate-limited requests; returns the function that stops listening. */
export function onRateLimited(listener: (retryAfterSeconds: number) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Reports that a request was refused by the rate limit, with the wait the server asked for. */
export function reportRateLimited(retryAfterSeconds: number): void {
  for (const listener of [...listeners]) listener(retryAfterSeconds);
}
