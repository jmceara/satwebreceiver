// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, MemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import absentValues from '../../../../tests/data/api/system-info-absent-values.json';
import sample from '../../../../tests/data/api/system-info.json';
import notFound from '../../../../tests/data/api/error-not-found.json';
import { routes } from '../../app/routes';
import { ApiClientError } from '../../api/errors';
import { isSystemInfo } from '../../api/guards';
import type { ChannelEvent, SystemInfo, SystemStatusData } from '../../api/types';
import { SYSTEM_STATUS_CHANNEL } from '../../api/types';
import type { SocketSubscriber } from '../../api/socket';
import { CATALOGS } from '../../i18n/catalog';
import { fakeSocketClient, TestProviders, type FakeSocketClient } from '../../test/providers';
import { installMatchMedia } from '../../test/matchMedia';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { WIDGET_REGISTRY } from './catalogue';
import { instance, pageOf } from '../../shared/widgets/testing';
import type { DashboardStyleDefinition } from '../../shared/widgets/types';
import { DashboardPage } from './DashboardPage';
import type { ProcessingServices } from './ProcessingBlock';
import type { SdrBlockServices } from './SdrBlock';
import type { MonitorServices } from './useMonitor';
import { UPTIME_TICK_MS, type DashboardServices } from './useSystemOverview';

/** The four blocks of the dashboard of before the styles, as the widgets they became (task 410 maps each card to a widget). */
const BLOCKS = pageOf(
  [instance('general', 'metric-table', { group: 'general' }), 0, 0, 6, 7],
  [instance('health', 'computer-health'), 6, 0, 6, 7],
  [instance('receiver', 'metric-table', { group: 'receiver' }), 0, 7, 6, 6],
  [instance('processing', 'metric-table', { group: 'processing' }), 6, 7, 6, 6],
);
const BLOCKS_STYLE: DashboardStyleDefinition = {
  id: 'widgets-story',
  titleKey: 'preferences.dashboardStyle.value.widgets-story',
  pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
  defaultDensity: 'comfortable',
  presets: { owner: { main: BLOCKS }, operator: { main: BLOCKS }, minimal: { main: BLOCKS } },
};

const SAMPLE = sample as SystemInfo;
const ABSENT = absentValues as SystemInfo;

const NO_MONITOR: MonitorServices = {
  api: {
    getMonitorSnapshot: () =>
      Promise.resolve({ sequence: 0, time: '2026-11-10T14:03:07.120Z', degradationLevel: 'normal', measurements: [] }),
  },
  socket: { subscribeMonitor: () => () => undefined },
};

const NO_PROCESSING: ProcessingServices = {
  pipelines: {
    api: {
      getPipelines: () => Promise.resolve({ instances: [] }),
    },
    socket: { subscribe: () => () => undefined },
  },
  monitor: NO_MONITOR,
};

const NO_SDR: SdrBlockServices = {
  api: {
    getSdrDevices: () => Promise.resolve({ revision: 1, lastScan: null, scanIntervalSeconds: 3, devices: [], drivers: [] }),
    rescanSdrDevices: () => Promise.reject(new Error('unused')),
    getSdrCapabilities: () => Promise.reject(new Error('unused')),
    probeSdrDevice: () => Promise.reject(new Error('unused')),
    getSdrDeviceStatus: () => Promise.reject(new Error('unused')),
    getSignalQuality: () => Promise.reject(new Error('unused')),
  },
  socket: { subscribe: () => () => undefined },
};

interface Harness {
  readonly services: DashboardServices;
  readonly client: FakeSocketClient;
  readonly getSystemInfo: ReturnType<typeof vi.fn<DashboardServices['api']['getSystemInfo']>>;
  readonly subscribers: Set<SocketSubscriber<SystemStatusData>>;
  readonly emit: (data: SystemStatusData) => void;
}

function harness(answer: () => Promise<SystemInfo>): Harness {
  const getSystemInfo = vi.fn<DashboardServices['api']['getSystemInfo']>(answer);
  const subscribers = new Set<SocketSubscriber<SystemStatusData>>();
  const services: DashboardServices = {
    api: { getSystemInfo },
    socket: {
      subscribeSystemStatus: (subscriber) => {
        subscribers.add(subscriber);
        return () => {
          subscribers.delete(subscriber);
        };
      },
    },
  };
  let seq = 0;
  const emit = (data: SystemStatusData) => {
    seq += 1;
    const event: ChannelEvent<SystemStatusData> = {
      channel: SYSTEM_STATUS_CHANNEL,
      seq,
      time: new Date().toISOString(),
      dropped: 0,
      data,
    };
    for (const subscriber of subscribers) subscriber.onEvent(event);
  };
  return { services, client: fakeSocketClient('open'), getSystemInfo, subscribers, emit };
}

function renderDashboard(h: Harness, language?: 'en' | 'pt-BR') {
  return render(
    <TestProviders socketClient={h.client} language={language}>
      <MemoryRouter>
        <DashboardPage services={h.services} monitorServices={NO_MONITOR} sdrServices={NO_SDR} processingServices={NO_PROCESSING} styleOverride={BLOCKS_STYLE} />
      </MemoryRouter>
    </TestProviders>,
  );
}

const tile = (label: string) => {
  const element = screen.getByText(label).closest('.stat');
  if (!(element instanceof HTMLElement)) throw new Error(`No tile labelled ${label}`);
  return element;
};

/** Lets the pending promise callbacks run under `act`; the code of each widget is loaded on demand (ADR-044), so a few turns are needed. */
const settle = () =>
  act(async () => {
    for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
  });

beforeAll(async () => {
  // The chart code reads the screen resolution when it is loaded; jsdom has no `matchMedia`.
  installMatchMedia();
  const media = window.matchMedia.bind(window);
  vi.stubGlobal('matchMedia', (query: string) => media(query));
  // The dynamic import of a widget needs real file access, which the fake timers of the tests below do not hold back.
  await import('../../shared/widgets/DashboardEngine');
  await Promise.all(
    WIDGET_REGISTRY.definitions.filter((definition) => definition.availability() === 'available').map((definition) => definition.load()),
  );
});

describe('Dashboard', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: false, now: new Date('2026-11-10T14:03:07.120Z') });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('uses the shared API samples as valid system information', () => {
    expect(isSystemInfo(SAMPLE)).toBe(true);
    expect(isSystemInfo(ABSENT)).toBe(true);
  });

  it('shows the five real values of the sample', async () => {
    const h = harness(() => Promise.resolve(SAMPLE));
    renderDashboard(h);
    await settle();
    expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    expect(tile('System state')).toHaveTextContent('Running');
    expect(tile('Uptime')).toHaveTextContent('01:02:05');
    expect(tile('Operating system')).toHaveTextContent('Debian GNU/Linux 12');
    expect(tile('Hardware model')).toHaveTextContent('Raspberry Pi 4 Model B Rev 1.4');
    expect(tile('Software version')).toHaveTextContent('0.1.0.137');
  });

  it('shows absent values as "—", and the reason of a Warning state', async () => {
    const h = harness(() => Promise.resolve(ABSENT));
    renderDashboard(h);
    await settle();
    expect(within(tile('Hardware model')).getByRole('img', { name: 'No value available' })).toHaveTextContent('—');
    expect(within(tile('Operating system')).getByRole('img', { name: 'No value available' })).toHaveTextContent('—');
    expect(tile('System state')).toHaveTextContent('Warning');
    // The reason comes from the catalog entry of its code, not from the backend's own text.
    expect(tile('System state')).toHaveTextContent(
      'The configured listening address is not local, but no administrator exists yet, so the station listens on this computer only.',
    );
    expect(tile('Software version')).toHaveTextContent('0.1.0');
  });

  it('shows only the operating system name when the version is absent', async () => {
    const h = harness(() => Promise.resolve({ ...SAMPLE, os: { name: 'Windows', version: null } }));
    renderDashboard(h);
    await settle();
    expect(tile('Operating system')).toHaveTextContent(/^Operating systemWindows$/);
  });

  it('shows the SDR block with its own content, never Not Implemented', async () => {
    const h = harness(() => Promise.resolve(SAMPLE));
    renderDashboard(h);
    await settle();
    const card = screen.getByRole('heading', { level: 2, name: 'SDR' }).closest('article');
    expect(card).not.toBeNull();
    expect(within(card as HTMLElement).getByText(/No SDR device was detected/)).toBeInTheDocument();
    expect(within(card as HTMLElement).queryByText('Not Implemented')).toBeNull();
  });

  it('shows the loading pattern, then an error with a retry that asks again', async () => {
    const answers = [
      () => Promise.reject(new ApiClientError({ kind: 'api', ...(notFound.error as { code: string; message: string }), status: 404, errorClass: 'not_found', requestId: 'REQ-9' })),
      () => Promise.resolve(SAMPLE),
    ];
    const h = harness(() => (answers.shift() as () => Promise<SystemInfo>)());
    renderDashboard(h);
    // The general information, resources, SDR and processing cards are loading.
    expect(screen.getAllByRole('status', { busy: true })).toHaveLength(4);
    await settle();
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    expect(screen.getByText('Request ID: REQ-9')).toBeInTheDocument();
    expect(screen.queryByText('Software version')).not.toBeInTheDocument();
    // The blocks that do not depend on data stay on the screen.
    expect(screen.getByRole('heading', { level: 2, name: 'SDR' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(h.getSystemInfo).toHaveBeenCalledTimes(2);
    expect(tile('Software version')).toHaveTextContent('0.1.0');
  });

  it('advances the uptime with the local clock and corrects it at each update', async () => {
    const h = harness(() => Promise.resolve(SAMPLE));
    renderDashboard(h);
    await settle();
    expect(tile('Uptime')).toHaveTextContent('01:02:05');
    act(() => {
      vi.advanceTimersByTime(UPTIME_TICK_MS * 3);
    });
    expect(tile('Uptime')).toHaveTextContent('01:02:08');

    act(() => {
      h.emit({ state: SAMPLE.state, uptimeSeconds: 4000 });
    });
    expect(tile('Uptime')).toHaveTextContent('01:06:40');
    act(() => {
      vi.advanceTimersByTime(UPTIME_TICK_MS * 2);
    });
    expect(tile('Uptime')).toHaveTextContent('01:06:42');
  });

  it('shows days when the uptime passes one day', async () => {
    const h = harness(() => Promise.resolve({ ...SAMPLE, uptimeSeconds: 2 * 86_400 + 3 * 3600 + 4 * 60 + 5 }));
    renderDashboard(h);
    await settle();
    expect(tile('Uptime')).toHaveTextContent('2 d 03:04:05');
  });

  it('follows the state of the live channel', async () => {
    const h = harness(() => Promise.resolve(SAMPLE));
    renderDashboard(h);
    await settle();
    act(() => {
      h.emit({
        state: { state: 'Error', reason: { code: 'api.not_implemented', message: 'x' }, since: SAMPLE.state.since },
        uptimeSeconds: 3730,
      });
    });
    expect(tile('System state')).toHaveTextContent('Error');
    expect(tile('System state')).toHaveTextContent('This function is not available in this version.');
  });

  it('marks the real-time values as outdated and stops the uptime while disconnected', async () => {
    const h = harness(() => Promise.resolve(SAMPLE));
    renderDashboard(h);
    await settle();
    act(() => {
      vi.advanceTimersByTime(UPTIME_TICK_MS * 2);
    });
    expect(tile('Uptime')).toHaveTextContent('01:02:07');
    expect(tile('Uptime')).not.toHaveTextContent('outdated');

    act(() => {
      h.client.setState('reconnecting');
    });
    expect(tile('Uptime')).toHaveTextContent('outdated');
    expect(tile('System state')).toHaveTextContent('outdated');
    // Static information is not marked.
    expect(tile('Software version')).not.toHaveTextContent('outdated');
    act(() => {
      vi.advanceTimersByTime(UPTIME_TICK_MS * 10);
    });
    expect(tile('Uptime')).toHaveTextContent('01:02:07');

    act(() => {
      h.client.setState('open');
    });
    expect(tile('Uptime')).not.toHaveTextContent('outdated');
    // The server sends the current value first after a reconnection, and it replaces the local count.
    act(() => {
      h.emit({ state: SAMPLE.state, uptimeSeconds: 3800 });
    });
    expect(tile('Uptime')).toHaveTextContent('01:03:20');
    act(() => {
      vi.advanceTimersByTime(UPTIME_TICK_MS * 2);
    });
    expect(tile('Uptime')).toHaveTextContent('01:03:22');
  });

  it('cancels the request and the subscription when the screen is left', () => {
    let signal: AbortSignal | undefined;
    const h = harness(() => new Promise<SystemInfo>(() => undefined));
    h.getSystemInfo.mockImplementation((options) => {
      signal = options?.signal;
      return new Promise<SystemInfo>(() => undefined);
    });
    const { unmount } = renderDashboard(h);
    expect(h.subscribers.size).toBe(1);
    unmount();
    expect(signal?.aborted).toBe(true);
    expect(h.subscribers.size).toBe(0);
  });

  it('is in Brazilian Portuguese, with the standard state names unchanged', async () => {
    const h = harness(() => Promise.resolve(SAMPLE));
    renderDashboard(h, 'pt-BR');
    await settle();
    expect(screen.getByRole('heading', { level: 2, name: 'Informações gerais' })).toBeInTheDocument();
    expect(tile('Estado do sistema')).toHaveTextContent('Running');
    expect(screen.getByText('Tempo de atividade')).toBeInTheDocument();
    expect(screen.getByText('Saúde do computador')).toBeInTheDocument();
    expect(screen.queryByText('Not Implemented')).toBeNull();
  });

  it('has texts for every key in both languages', () => {
    const keys = [...CATALOGS.en.keys()].filter((key) => key.startsWith('dashboard.'));
    expect(keys.length).toBeGreaterThan(10);
    for (const key of keys) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
  });
});

describe('Dashboard accessibility', () => {
  it('has no accessibility violations in both themes, with data and in the error state', async () => {
    const ready = harness(() => Promise.resolve(SAMPLE));
    // Real timers: the accessibility engine needs them.
    await act(async () => {
      render(
        <TestProviders socketClient={ready.client}>
          <DashboardPage services={ready.services} styleOverride={BLOCKS_STYLE} />
        </TestProviders>,
      );
      await Promise.resolve();
    });
    expect(document.querySelector('.stats')).not.toBeNull();
    document.body.innerHTML = '';
    await expectAccessibleInBothThemes(
      <TestProviders>
        <DashboardPage services={harness(() => new Promise<SystemInfo>(() => undefined)).services} styleOverride={BLOCKS_STYLE} />
      </TestProviders>,
    );
  });
});

describe('Dashboard route', () => {
  it('is the index route of the Advanced mode, reachable from the menu with aria-current', async () => {
    window.localStorage.setItem('swr.interfaceMode', 'advanced');
    vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
    render(
      <TestProviders>
        <RouterProvider router={createMemoryRouter(routes, { initialEntries: ['/'] })} />
      </TestProviders>,
    );
    const menu = screen.getByRole('navigation', { name: 'Main menu' });
    expect(within(menu).getByRole('link', { name: 'Dashboard' })).toHaveAttribute('aria-current', 'page');
    expect(await screen.findByRole('button', { name: 'Edit dashboard' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    window.localStorage.clear();
    vi.unstubAllGlobals();
  });
});
