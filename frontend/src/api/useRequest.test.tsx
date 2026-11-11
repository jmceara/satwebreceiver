// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { ApiClientError } from './errors';
import { useRequest } from './useRequest';

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve: (value: T) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function Screen({ load }: { load: (signal: AbortSignal) => Promise<string> }) {
  const request = useRequest(load);
  return (
    <div>
      <p data-testid="status">{request.status}</p>
      <p data-testid="data">{request.data ?? 'none'}</p>
      <p data-testid="error">{request.status === 'error' ? 'failed' : 'ok'}</p>
      <button type="button" onClick={request.reload}>
        reload
      </button>
    </div>
  );
}

const status = () => screen.getByTestId('status').textContent;

describe('useRequest', () => {
  it('goes from loading to success', async () => {
    const pending = deferred<string>();
    render(<Screen load={() => pending.promise} />);
    expect(status()).toBe('loading');
    await act(async () => {
      pending.resolve('value');
      await pending.promise;
    });
    expect(status()).toBe('success');
    expect(screen.getByTestId('data')).toHaveTextContent('value');
  });

  it('reports an error and runs again on reload, keeping the last data meanwhile', async () => {
    const calls: Deferred<string>[] = [];
    const load = () => {
      const call = deferred<string>();
      calls.push(call);
      return call.promise;
    };
    render(<Screen load={load} />);
    await act(async () => {
      calls[0]?.resolve('first');
      await calls[0]?.promise;
    });
    act(() => {
      screen.getByRole('button', { name: 'reload' }).click();
    });
    expect(status()).toBe('loading');
    expect(screen.getByTestId('data')).toHaveTextContent('first');
    await act(async () => {
      calls[1]?.reject(new TypeError('boom'));
      await calls[1]?.promise.catch(() => undefined);
    });
    expect(status()).toBe('error');
    expect(screen.getByTestId('data')).toHaveTextContent('first');
    expect(calls).toHaveLength(2);
  });

  it('cancels the request when the screen is left, and ignores the late answer', async () => {
    const pending = deferred<string>();
    let signal: AbortSignal | undefined;
    const { unmount } = render(
      <Screen
        load={(s) => {
          signal = s;
          return pending.promise;
        }}
      />,
    );
    unmount();
    expect(signal?.aborted).toBe(true);
    await act(async () => {
      pending.resolve('late');
      await pending.promise;
    });
    // Nothing to assert on the DOM: the point is that no state update was attempted after unmount.
    expect(signal?.aborted).toBe(true);
  });

  it('does not treat a request cancelled by the client as a failure', async () => {
    const pending = deferred<string>();
    render(<Screen load={() => pending.promise} />);
    await act(async () => {
      pending.reject(new ApiClientError({ kind: 'aborted', code: 'client.aborted', message: 'aborted', status: null }));
      await pending.promise.catch(() => undefined);
    });
    expect(status()).toBe('loading');
  });

  it('runs a new request when the load function changes and drops the superseded one', async () => {
    const first = deferred<string>();
    const second = deferred<string>();
    const signals: AbortSignal[] = [];
    const loadA = (s: AbortSignal) => {
      signals.push(s);
      return first.promise;
    };
    const loadB = (s: AbortSignal) => {
      signals.push(s);
      return second.promise;
    };
    const { rerender } = render(<Screen load={loadA} />);
    rerender(<Screen load={loadB} />);
    expect(signals[0]?.aborted).toBe(true);
    await act(async () => {
      first.resolve('stale answer');
      second.resolve('current answer');
      await Promise.all([first.promise, second.promise]);
    });
    expect(screen.getByTestId('data')).toHaveTextContent('current answer');
  });
});
