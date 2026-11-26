// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { logsExportUrl, logsQueryString, logsSubscriptionParams } from '../../api/logs';
import { createErrorReporter, REPORT_LIMIT, REPORT_WINDOW_MS } from '../../api/reportError';
import type { SocketSubscriber } from '../../api/socket';
import type { LogBatch, LogEntry, LogsPage as LogsPageBody, LogsQuery } from '../../api/types';
import { isLogBatch, isLogsPage } from '../../api/guards';
import { TestProviders } from '../../test/providers';
import { entryKey, prepend, timeText, utcFromLocal } from './logsModel';
import { LogsPage } from './LogsPage';
import type { LogServices } from './useLogs';

function entry(seq: number, overrides: Partial<LogEntry> = {}): LogEntry {
  return {
    seq,
    time: `2026-11-11T10:00:${String(seq).padStart(2, '0')}.250Z`,
    level: 'information',
    category: 'SDR',
    message: `device ${String(seq)} opened`,
    fields: { device: 'airspy' },
    ...overrides,
  };
}

function page(entries: readonly LogEntry[], extra: Partial<LogsPageBody> = {}): LogsPageBody {
  return { entries, total: entries.length, complete: true, more: false, offset: 0, limit: 50, source: 'files', ...extra };
}

interface Harness {
  readonly services: LogServices;
  readonly getLogs: ReturnType<typeof vi.fn>;
  readonly subscribe: ReturnType<typeof vi.fn>;
  readonly push: (batch: LogBatch, dropped?: number) => void;
  readonly stale: () => void;
}

function harness(history: LogsPageBody = page([entry(2), entry(1)])): Harness {
  let subscriber: SocketSubscriber<LogBatch> | null = null;
  const getLogs = vi.fn<(query: LogsQuery) => Promise<LogsPageBody>>(() => Promise.resolve(history));
  const subscribe = vi.fn((...args: unknown[]) => {
    subscriber = args[2] as SocketSubscriber<LogBatch>;
    return () => {
      subscriber = null;
    };
  });
  return {
    services: { api: { getLogs }, socket: { subscribe } as never },
    getLogs,
    subscribe,
    push: (data, dropped = 0) => {
      subscriber?.onEvent({ channel: 'logs.entries', seq: 1, time: '2026-11-11T10:00:00.000Z', dropped, data });
    },
    stale: () => {
      subscriber?.onStale?.();
    },
  };
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 20; i += 1) await Promise.resolve();
  });

function show(h: Harness, language?: 'pt-BR') {
  return render(
    <TestProviders language={language}>
      <LogsPage services={h.services} />
    </TestProviders>,
  );
}

afterEach(() => {
  vi.useRealTimers();
});

describe('Logs: the live view', () => {
  it('subscribes with the filter, shows the entries newest first and opens their fields', async () => {
    const h = harness();
    show(h);
    await settle();
    expect(screen.getByRole('heading', { level: 1, name: 'Logs' })).toBeInTheDocument();
    expect(screen.getByText('Waiting for entries')).toBeInTheDocument();
    expect(h.subscribe.mock.calls[0]?.[0]).toBe('logs.entries');
    expect(h.subscribe.mock.calls[0]?.[3]).toEqual({});

    act(() => {
      h.push({ entries: [entry(1), entry(2, { level: 'error', category: 'Image', message: 'image rejected' })], skipped: 0 });
    });
    const table = screen.getByRole('table', { name: 'Live log entries, newest first' });
    const rows = within(table).getAllByRole('row');
    // Header, then the newest (seq 2) first.
    expect(rows[1]).toHaveTextContent('image rejected');
    expect(rows[1]).toHaveTextContent('Error');
    expect(rows[1]).toHaveTextContent('Image');
    expect(rows[2]).toHaveTextContent('device 1 opened');
    expect(screen.getByText('2 entries on screen')).toBeInTheDocument();

    // The name starts with the visible message (WCAG 2.5.3, axe label-content-name-mismatch; task 337).
    const open = screen.getByRole('button', { name: /^device 1 opened, Show the details of the entry at 2026-11-11 10:00:01\.250$/u });
    expect(open).not.toHaveAttribute('aria-label');
    fireEvent.click(open);
    expect(screen.getByText('airspy')).toBeInTheDocument();
    expect(screen.getByText('device')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /^device 1 opened, Hide the details of the entry at 2026-11-11 10:00:01\.250$/u }));
    expect(screen.queryByText('airspy')).toBeNull();
  });

  it('subscribes again with the new filter and starts from an empty screen', async () => {
    const h = harness();
    show(h);
    await settle();
    act(() => {
      h.push({ entries: [entry(1)], skipped: 0 });
    });
    fireEvent.click(screen.getByRole('button', { name: 'SDR' }));
    fireEvent.change(screen.getByLabelText('Level and worse'), { target: { value: 'warning' } });
    await settle();
    const last = h.subscribe.mock.calls.at(-1);
    expect(last?.[3]).toEqual({ categories: ['SDR'], level: 'warning' });
    expect(screen.getByText('Waiting for entries')).toBeInTheDocument();
  });

  it('applies the search a moment after the last keystroke', async () => {
    vi.useFakeTimers();
    const h = harness();
    show(h);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByLabelText('Search'), { target: { value: 'airspy' } });
    expect(h.subscribe).toHaveBeenCalledTimes(1);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(400);
    });
    expect(h.subscribe.mock.calls.at(-1)?.[3]).toEqual({ text: 'airspy' });
  });

  it('pauses without showing new entries, says how many it missed, and clears the screen', async () => {
    const h = harness();
    show(h);
    await settle();
    act(() => {
      h.push({ entries: [entry(1)], skipped: 0 });
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    act(() => {
      h.push({ entries: [entry(2), entry(3)], skipped: 0 });
    });
    expect(screen.getByText('2 entries arrived while paused and are not shown. They are in the History.')).toBeInTheDocument();
    expect(screen.getByText('1 entry on screen')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Resume' }));
    act(() => {
      h.push({ entries: [entry(4)], skipped: 0 });
    });
    expect(screen.getByText('2 entries on screen')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Clear the screen' }));
    expect(screen.getByText('Waiting for entries')).toBeInTheDocument();
  });

  it('shows what was lost on the way and the loss of the connection', async () => {
    const h = harness();
    show(h);
    await settle();
    act(() => {
      h.push({ entries: [entry(1)], skipped: 40 }, 2);
    });
    expect(screen.getByText('Some entries did not reach this screen')).toBeInTheDocument();
    expect(screen.getByText(/40 entries and 2 messages were lost/)).toBeInTheDocument();
    act(() => {
      h.stale();
    });
    expect(screen.getByText('Connection lost')).toBeInTheDocument();
    act(() => {
      h.push({ entries: [entry(2)], skipped: 0 });
    });
    expect(screen.queryByText('Connection lost')).toBeNull();
  });

  it('keeps at most the latest 500 entries', () => {
    const many = Array.from({ length: 600 }, (_, i) => entry(i + 1, { time: `2026-11-11T10:${String(Math.floor(i / 60)).padStart(2, '0')}:${String(i % 60).padStart(2, '0')}.000Z` }));
    const kept = prepend([], many);
    expect(kept).toHaveLength(500);
    expect(kept[0]?.seq).toBe(600);
    // An entry already on screen is not added twice.
    expect(prepend(kept, [many[599] as LogEntry])).toHaveLength(500);
    expect(entryKey(entry(3))).toBe('2026-11-11T10:00:03.250Z#3');
  });
});

describe('Logs: the history', () => {
  it('asks for a page under the filters and the range, and offers the exports of the same filters', async () => {
    const h = harness(page([entry(2), entry(1)], { total: 120, more: true }));
    show(h);
    await settle();
    fireEvent.click(screen.getByRole('tab', { name: 'History' }));
    await settle();
    expect(h.getLogs.mock.calls[0]?.[0]).toMatchObject({ offset: 0, limit: 50 });
    expect(screen.getByText('120 entries match')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Log history, newest first' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Image' }));
    fireEvent.change(screen.getByLabelText('From (UTC)'), { target: { value: '2026-11-11T10:00' } });
    await settle();
    const query = h.getLogs.mock.calls.at(-1)?.[0] as LogsQuery;
    expect(query).toMatchObject({ categories: ['Image'], from: '2026-11-11T10:00:00Z', offset: 0 });
    const text = screen.getByRole('link', { name: 'Export as text' });
    expect(text).toHaveAttribute('href', '/api/v1/logs/export?from=2026-11-11T10%3A00%3A00Z&category=Image&format=text');
    expect(screen.getByRole('link', { name: 'Export as JSON lines' }).getAttribute('href')).toContain('format=jsonl');
    expect(screen.getByRole('link', { name: 'Diagnostic bundle' })).toHaveAttribute('href', '/api/v1/logs/bundle');

    fireEvent.click(screen.getByRole('button', { name: /^Page 2/ }));
    await settle();
    expect(h.getLogs.mock.calls.at(-1)?.[0]).toMatchObject({ offset: 50 });
  });

  it('says when nothing matches, when the read stopped early and when only memory is searched', async () => {
    const h = harness(page([], { total: 0, complete: false, source: 'memory' }));
    show(h);
    fireEvent.click(screen.getByRole('tab', { name: 'History' }));
    await settle();
    expect(screen.getByText('No entries match')).toBeInTheDocument();
    expect(screen.getByText('The search stopped early')).toBeInTheDocument();
    expect(screen.getByText('Only recent entries')).toBeInTheDocument();
  });

  it('shows a failure of the request and tries again', async () => {
    const h = harness();
    h.getLogs.mockRejectedValueOnce(new Error('offline'));
    show(h);
    fireEvent.click(screen.getByRole('tab', { name: 'History' }));
    await settle();
    fireEvent.click(screen.getByRole('button', { name: /try again|retry/i }));
    await settle();
    expect(screen.getByText('2 entries match')).toBeInTheDocument();
  });
});

describe('Logs in Brazilian Portuguese', () => {
  it('has the screen, the filters and the actions translated', async () => {
    const h = harness();
    show(h, 'pt-BR');
    await settle();
    expect(screen.getByRole('heading', { level: 1, name: 'Logs' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Ao vivo' })).toBeInTheDocument();
    expect(screen.getByLabelText('Nível e piores')).toBeInTheDocument();
    expect(screen.getByText('Aguardando entradas')).toBeInTheDocument();
    act(() => {
      h.push({ entries: [entry(1, { level: 'warning' })], skipped: 0 });
    });
    expect(within(screen.getByRole('table')).getByText('Aviso')).toBeInTheDocument();
    expect(screen.getByText('1 entrada na tela')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Histórico' }));
    await settle();
    expect(screen.getByText('2 entradas correspondem')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Pacote de diagnóstico' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Exportar como texto' })).toBeInTheDocument();
  });
});

describe('the helpers of the log', () => {
  it('builds the query and the export address', () => {
    expect(logsQueryString({})).toBe('');
    expect(logsQueryString({ categories: ['SDR', 'Image'], level: 'warning', text: ' open device ', offset: 50, limit: 50 })).toBe(
      '?category=SDR%2CImage&level=warning&q=open+device&offset=50&limit=50',
    );
    expect(logsExportUrl({ text: 'x', offset: 100, limit: 10 }, 'jsonl')).toBe('/api/v1/logs/export?q=x&format=jsonl');
    expect(logsSubscriptionParams({ categories: [], text: '  ' })).toEqual({});
    expect(logsSubscriptionParams({ level: 'error', categories: ['SDR'] })).toEqual({ level: 'error', categories: ['SDR'] });
  });

  it('reads a time as UTC and refuses a moment that does not exist', () => {
    expect(utcFromLocal('2026-11-11T10:05')).toBe('2026-11-11T10:05:00Z');
    expect(utcFromLocal('2026-02-30T10:05')).toBeNull();
    expect(utcFromLocal('')).toBeNull();
    expect(timeText('2026-11-11T10:00:01.250123Z')).toBe('2026-11-11 10:00:01.250');
    expect(timeText('odd')).toBe('odd');
  });

  it('checks the messages of the server', () => {
    expect(isLogsPage(page([entry(1)]))).toBe(true);
    expect(isLogsPage({ ...page([entry(1)]), source: 'cloud' })).toBe(false);
    expect(isLogsPage({ ...page([]), entries: [{ ...entry(1), level: 'loud' }] })).toBe(false);
    expect(isLogBatch({ entries: [entry(1)], skipped: 0 })).toBe(true);
    expect(isLogBatch({ entries: [entry(1)] })).toBe(false);
    expect(isLogBatch({ entries: [{ ...entry(1), fields: { a: 1 } }], skipped: 0 })).toBe(false);
  });
});

describe('the report of the interface errors', () => {
  function reporter(now: { value: number }) {
    const send = vi.fn((...args: unknown[]) => Promise.resolve(args.length > 0 ? null : null));
    return { send, reporter: createErrorReporter({ send, now: () => now.value, path: () => '/logs' }) };
  }

  it('sends the message, the stack and the path, and each message once per window', () => {
    const now = { value: 1_000_000 };
    const { send, reporter: r } = reporter(now);
    r.report(new TypeError('x is undefined'), 'LogsPage');
    r.report(new TypeError('x is undefined'), 'LogsPage');
    expect(send).toHaveBeenCalledTimes(1);
    expect(send.mock.calls[0]?.[0]).toMatchObject({ level: 'error', message: 'TypeError: x is undefined', component: 'LogsPage', url: '/logs' });
    now.value += REPORT_WINDOW_MS;
    r.report(new TypeError('x is undefined'));
    expect(send).toHaveBeenCalledTimes(2);
  });

  it('sends at most five different reports per window', () => {
    const now = { value: 5_000_000 };
    const { send, reporter: r } = reporter(now);
    for (let i = 0; i < REPORT_LIMIT + 4; i += 1) r.report(`failure ${String(i)}`);
    expect(send).toHaveBeenCalledTimes(REPORT_LIMIT);
  });

  it('cuts long texts, never throws when sending fails, and listens to the browser', async () => {
    const now = { value: 9_000_000 };
    const send = vi.fn((...args: unknown[]) => Promise.reject(new Error(String(args.length))));
    const target = new EventTarget();
    const r = createErrorReporter({ send, now: () => now.value, path: () => '/x' });
    const stop = r.listen(target);
    target.dispatchEvent(Object.assign(new Event('error'), { error: new Error('a'.repeat(900)), message: '' }));
    target.dispatchEvent(Object.assign(new Event('unhandledrejection'), { reason: 'rejected' }));
    await Promise.resolve();
    expect(send).toHaveBeenCalledTimes(2);
    expect((send.mock.calls[0]?.[0] as { message: string }).message.length).toBeLessThanOrEqual(500);
    stop();
    target.dispatchEvent(Object.assign(new Event('unhandledrejection'), { reason: 'more' }));
    expect(send).toHaveBeenCalledTimes(2);
  });
});
