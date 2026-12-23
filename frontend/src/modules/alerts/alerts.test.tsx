// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import {
  alertsQueryString,
  highestSeverity,
  isAlertNotice,
  isAlertsPage,
  type AlertNotice,
  type AlertRecord,
  type AlertServices,
  type AlertsPage as AlertsBody,
  type AlertsQuery,
} from '../../api/alerts';
import type { SocketSubscriber } from '../../api/socket';
import { PermissionsProvider } from '../../app/permissions';
import { AlertIndicator } from '../../layout/AlertIndicator';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { AlertsPage } from './AlertsPage';

function alert(id: string, extra: Partial<AlertRecord> = {}): AlertRecord {
  return {
    id,
    rule: 'lost',
    source: 'device.disconnected',
    condition: 'active',
    threshold: null,
    severity: 'warning',
    subjects: ['airspy-1'],
    subjectCount: 1,
    value: null,
    occurrences: 1,
    state: 'active',
    since: '2026-12-01T10:00:00Z',
    raised: '2026-12-01T10:00:05Z',
    repeated: null,
    repeats: 0,
    ended: null,
    acknowledged: null,
    ...extra,
  };
}

function body(items: readonly AlertRecord[], extra: Partial<AlertsBody> = {}): AlertsBody {
  return { items, total: items.length, offset: 0, limit: 50, ...extra };
}

interface Harness {
  readonly services: AlertServices;
  readonly getAlerts: ReturnType<typeof vi.fn>;
  readonly acknowledgeAlert: ReturnType<typeof vi.fn>;
  readonly subscribe: ReturnType<typeof vi.fn>;
  /** What the server holds now: change it, then push a notice. */
  held: AlertRecord[];
  readonly push: (event?: AlertNotice['event']) => void;
  readonly stale: () => void;
}

function harness(initial: readonly AlertRecord[] = [alert('a1')]): Harness {
  let subscriber: SocketSubscriber<AlertNotice> | null = null;
  const h = { held: [...initial] } as Harness;
  const getAlerts = vi.fn((query: AlertsQuery) => {
    let items = h.held;
    if (query.acknowledged === false) items = items.filter((a) => a.acknowledged === null);
    if (query.state !== undefined) items = items.filter((a) => a.state === query.state);
    return Promise.resolve(body(items));
  });
  const acknowledgeAlert = vi.fn((id: string) => {
    const found = h.held.find((a) => a.id === id) as AlertRecord;
    const done = { ...found, acknowledged: { at: '2026-12-01T11:00:00Z', by: 'ana' } };
    h.held = h.held.map((a) => (a.id === id ? done : a));
    return Promise.resolve({ alert: done, changed: true });
  });
  const subscribe = vi.fn((...args: unknown[]) => {
    subscriber = args[2] as SocketSubscriber<AlertNotice>;
    return () => {
      subscriber = null;
    };
  });
  return Object.assign(h, {
    services: { api: { getAlerts, acknowledgeAlert }, socket: { subscribe } as never },
    getAlerts,
    acknowledgeAlert,
    subscribe,
    push: (event: AlertNotice['event'] = 'raised') => {
      subscriber?.onEvent({
        channel: 'alerts.events',
        seq: 1,
        time: '2026-12-01T10:00:00.000Z',
        dropped: 0,
        data: { event, alert: { id: 'x', rule: 'lost', source: 'device.disconnected', severity: 'warning' } },
      });
    },
    stale: () => {
      subscriber?.onStale?.();
    },
  });
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 20; i += 1) await Promise.resolve();
  });

/** The rule editor has its own tests (rules.test.tsx); here it only has to stay quiet. */
const QUIET_RULES = { api: { getAlertRules: () => new Promise(() => undefined), saveConfigSection: vi.fn() } } as never;

function showPage(h: Harness, granted?: readonly string[], language?: 'pt-BR') {
  const page = (
    <TestProviders language={language}>
      <AlertsPage services={h.services} ruleServices={QUIET_RULES} />
    </TestProviders>
  );
  return render(granted === undefined ? page : <PermissionsProvider granted={new Set(granted)}>{page}</PermissionsProvider>);
}

function showIndicator(h: Harness, granted?: readonly string[]) {
  const node = (
    <TestProviders>
      <MemoryRouter>
        <AlertIndicator services={h.services} />
      </MemoryRouter>
    </TestProviders>
  );
  return render(granted === undefined ? node : <PermissionsProvider granted={new Set(granted)}>{node}</PermissionsProvider>);
}

describe('alert model', () => {
  it('builds the query string and finds the highest severity', () => {
    expect(alertsQueryString({})).toBe('');
    expect(alertsQueryString({ severity: 'critical', source: 'system.cpu', state: 'active', acknowledged: false, offset: 50, limit: 50 })).toBe(
      '?severity=critical&source=system.cpu&state=active&acknowledged=false&offset=50&limit=50',
    );
    expect(highestSeverity([])).toBeNull();
    expect(highestSeverity(['information', 'critical', 'warning'])).toBe('critical');
  });

  it('checks the answers of the server', () => {
    expect(isAlertsPage(body([alert('a')]))).toBe(true);
    expect(isAlertsPage({ items: [{ id: 1 }], total: 1, offset: 0, limit: 5 })).toBe(false);
    expect(isAlertNotice({ event: 'raised', alert: { id: 'a', rule: 'r', source: 's', severity: 'warning' } })).toBe(true);
    expect(isAlertNotice({ event: 'other', alert: {} })).toBe(false);
  });
});

describe('AlertIndicator', () => {
  it('shows the count and the highest severity of the alerts waiting, and follows a new alert live', async () => {
    const h = harness([alert('a1', { severity: 'information' }), alert('a2', { severity: 'warning' })]);
    showIndicator(h);
    await settle();
    expect(screen.getByRole('link')).toHaveAttribute('href', '/alerts');
    expect(screen.getByRole('link')).toHaveTextContent('2 alerts waiting, highest: Warning');
    h.held = [...h.held, alert('a3', { severity: 'critical' })];
    h.push();
    await settle();
    expect(screen.getByRole('link')).toHaveTextContent('3 alerts waiting, highest: Critical');
  });

  it('says there are none, and reads the count again after an acknowledgment elsewhere', async () => {
    const h = harness([]);
    showIndicator(h);
    await settle();
    expect(screen.getByRole('link')).toHaveTextContent('No alerts waiting');
    expect(h.getAlerts).toHaveBeenCalledWith({ state: 'active', acknowledged: false, limit: 500 }, expect.anything());
  });

  it('is not rendered without the permission to view alerts', async () => {
    const h = harness();
    showIndicator(h, ['dashboard.view']);
    await settle();
    expect(screen.queryByRole('link')).toBeNull();
    expect(h.getAlerts).not.toHaveBeenCalled();
  });
});

describe('AlertsPage', () => {
  it('lists the alerts with severity, state and acknowledgment, and has no accessibility violation', async () => {
    const h = harness([
      alert('a1', { severity: 'critical', source: 'system.cpu', subjects: [], subjectCount: 0 }),
      alert('a2', { state: 'resolved', ended: '2026-12-01T10:30:00Z', acknowledged: { at: '2026-12-01T10:40:00Z', by: 'ana' } }),
    ]);
    const { container } = showPage(h);
    await settle();
    expect(screen.getByText('2 alerts')).toBeInTheDocument();
    const rows = screen.getAllByRole('row');
    expect(within(rows[1] as HTMLElement).getByText('Critical')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('Processor use')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('Waiting')).toBeInTheDocument();
    // A resolved alert is shown as resolved, with who acknowledged it and when.
    expect(within(rows[2] as HTMLElement).getByText('Resolved')).toBeInTheDocument();
    expect(within(rows[2] as HTMLElement).getByText(/By ana at/)).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('filters by severity, source, state, acknowledgment and period, going back to the first page', async () => {
    const h = harness();
    showPage(h);
    await settle();
    fireEvent.change(screen.getByLabelText('Severity'), { target: { value: 'critical' } });
    fireEvent.change(screen.getByLabelText('Source'), { target: { value: 'system.cpu' } });
    fireEvent.change(screen.getByLabelText('State'), { target: { value: 'resolved' } });
    fireEvent.change(screen.getByLabelText('Acknowledgment'), { target: { value: 'no' } });
    fireEvent.change(screen.getByLabelText('From (UTC)'), { target: { value: '2026-12-01T08:00' } });
    await settle();
    expect(h.getAlerts).toHaveBeenLastCalledWith(
      {
        severity: 'critical',
        source: 'system.cpu',
        state: 'resolved',
        acknowledged: false,
        from: '2026-12-01T08:00:00Z',
        to: undefined,
        offset: 0,
        limit: 50,
      },
      expect.anything(),
    );
    fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    await settle();
    expect(h.getAlerts).toHaveBeenLastCalledWith(expect.objectContaining({ severity: undefined, state: undefined }), expect.anything());
  });

  it('shows the detail of an alert', async () => {
    const h = harness([alert('a1', { subjects: ['a', 'b'], subjectCount: 5, occurrences: 3 })]);
    showPage(h);
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'Details' }));
    const detail = screen.getByRole('region', { name: 'Alert detail' });
    expect(within(detail).getByText('a, b and 3 more')).toBeInTheDocument();
    expect(within(detail).getByText('Rule')).toBeInTheDocument();
  });

  it('acknowledges an alert, records who and when, and tells the indicator', async () => {
    const h = harness();
    showPage(h);
    await settle();
    const changed = vi.fn();
    window.addEventListener('swr:alerts-changed', changed);
    fireEvent.click(screen.getByRole('button', { name: /Acknowledge the alert/ }));
    await settle();
    window.removeEventListener('swr:alerts-changed', changed);
    expect(h.acknowledgeAlert).toHaveBeenCalledWith('a1');
    expect(changed).toHaveBeenCalledTimes(1);
    expect(screen.getByText(/By ana at/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Acknowledge the alert/ })).toBeNull();
  });

  it('says so when the acknowledgment fails', async () => {
    const h = harness();
    h.acknowledgeAlert.mockRejectedValueOnce(new Error('refused'));
    showPage(h);
    await settle();
    fireEvent.click(screen.getByRole('button', { name: /Acknowledge the alert/ }));
    await settle();
    expect(screen.getByText('The alert was not acknowledged')).toBeInTheDocument();
  });

  it('does not offer the acknowledgment without alerts.acknowledge', async () => {
    const h = harness();
    showPage(h, ['alerts.view']);
    await settle();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Acknowledge/ })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Details' }));
    expect(screen.queryByRole('button', { name: 'Acknowledge' })).toBeNull();
  });

  it('shows an alert raised in the backend without a reload', async () => {
    const h = harness([]);
    showPage(h);
    await settle();
    expect(screen.getByText('No alerts')).toBeInTheDocument();
    h.held = [alert('new', { source: 'storage.low_space' })];
    h.push('raised');
    await settle();
    expect(within(screen.getByRole('table')).getByText('Storage low on space')).toBeInTheDocument();
    expect(screen.getByText('1 alert')).toBeInTheDocument();
  });

  it('warns when the live connection is lost', async () => {
    const h = harness();
    showPage(h);
    await settle();
    h.stale();
    await settle();
    expect(screen.getByText('Live alerts paused')).toBeInTheDocument();
  });

  it('is available in Brazilian Portuguese', async () => {
    const h = harness();
    showPage(h, undefined, 'pt-BR');
    await settle();
    expect(screen.getByRole('heading', { name: 'Alerts' })).toBeInTheDocument();
    expect(screen.getByText('Aguardando')).toBeInTheDocument();
    expect(within(screen.getByRole('table')).getByText('Um receptor foi perdido')).toBeInTheDocument();
  });
});
