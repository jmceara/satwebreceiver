// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import sample from '../../../../tests/data/api/system-info.json';
import type { SystemInfo } from '../../api/types';
import type { UiPreferencesAnswer, UiPreferencesClient } from '../../api/uiPreferences';
import { PermissionsProvider, PERMISSIONS } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { DASHBOARD_PRESETS, PreferencesContext, PreferencesService, type DashboardPreset } from '../../shared/preferences';
import { gridOf, materialize } from '../../shared/widgets/layout';
import { isDrawn, visibilityOf, UNKNOWN_SIZE } from '../../shared/widgets/registry';
import { COLUMNS, DEVICE_CLASSES, type DeviceClass, type PageLayout } from '../../shared/widgets/types';
import { WIDGET_REGISTRY } from './catalogue';
import { DashboardPage } from './DashboardPage';
import { DASHBOARD_STYLES_DATA } from './styles';
import { measurement, snapshot, transport } from './widgets/historyTesting';

vi.mock('uplot', async () => (await import('./widgets/historyTesting')).fakeUplot([]));

const ANALYTICS = DASHBOARD_STYLES_DATA['clean-analytics'];
if (ANALYTICS === undefined) throw new Error('Style B is missing');
const PAGES = ['overview', 'sdr', 'processing', 'system'] as const;

const pageOf = (preset: DashboardPreset, id: string): PageLayout => {
  const page = ANALYTICS.presets[preset][id];
  if (page === undefined) throw new Error(`No ${id} page in ${preset}`);
  return page;
};

const sizeOfPage = (page: PageLayout) => {
  const types = new Map(page.widgets.map((widget) => [widget.id, widget.type]));
  return (id: string, target: DeviceClass) => (WIDGET_REGISTRY.get(types.get(id) ?? '')?.sizes ?? UNKNOWN_SIZE)[target];
};

describe('the definition of style B (clean-analytics)', () => {
  it('has four pages as tabs, the health header and the range, and calm spacing', () => {
    expect(ANALYTICS.pages.map((entry) => entry.id)).toEqual(PAGES);
    expect(ANALYTICS.chrome).toEqual({ analytics: true, range: true });
    expect(ANALYTICS.defaultDensity).toBe('comfortable');
  });

  it.each(DASHBOARD_PRESETS)('the %s preset uses fixed identifiers, types the product has and nothing that is not implemented', (preset) => {
    for (const id of PAGES) {
      const page = pageOf(preset, id);
      const ids = page.widgets.map((widget) => widget.id);
      expect(new Set(ids).size, `${preset} ${id}`).toBe(ids.length);
      for (const widget of page.widgets) {
        expect(WIDGET_REGISTRY.get(widget.type), widget.type).toBeDefined();
        expect(WIDGET_REGISTRY.get(widget.type)?.availability(), widget.type).toBe('available');
      }
    }
  });

  it.each(PAGES)('places every widget of the owner page %s on the 12 columns, none over another', (id) => {
    const places = pageOf('owner', id).grids.pc ?? [];
    expect(places.map((place) => place.id).sort()).toEqual(pageOf('owner', id).widgets.map((widget) => widget.id).sort());
    for (const place of places) {
      expect(place.x + place.w).toBeLessThanOrEqual(COLUMNS.pc);
      for (const other of places) {
        if (other.id === place.id) continue;
        const apart = place.x + place.w <= other.x || other.x + other.w <= place.x || place.y + place.h <= other.y || other.y + other.h <= place.y;
        expect(apart, `${place.id} and ${other.id}`).toBe(true);
      }
    }
  });

  it('leaves the health to the header above every page, and the minimal preset has the first four figures, the packets and the path', () => {
    for (const id of PAGES) expect(pageOf('owner', id).widgets.map((widget) => widget.type), id).not.toContain('health-summary');
    expect(pageOf('minimal', 'overview').widgets.map((widget) => widget.id)).toEqual(['card-snr', 'card-loss', 'card-images', 'card-temperature', 'chart-packets', 'path']);
  });

  it.each(DEVICE_CLASSES)('derives a grid for %s that places every widget of every page inside the columns', (deviceClass) => {
    for (const id of PAGES) {
      const page = pageOf('owner', id);
      const places = gridOf(page, deviceClass, sizeOfPage(page));
      expect(places).toHaveLength(page.widgets.length);
      for (const place of places) expect(place.x + place.w).toBeLessThanOrEqual(COLUMNS[deviceClass]);
    }
  });

  it('draws every widget of every page for a person who may see the station', () => {
    for (const id of PAGES) {
      for (const widget of pageOf('owner', id).widgets) {
        expect(isDrawn(visibilityOf(WIDGET_REGISTRY.get(widget.type), { can: () => true })), widget.type).toBe(true);
      }
    }
  });

  it('materializes every page, the minimal preset keeping the other tabs of the owner', () => {
    const minimal = materialize(ANALYTICS, WIDGET_REGISTRY, { preset: 'minimal', pages: {} }, 'owner');
    expect(Object.keys(minimal.pages)).toEqual([...PAGES]);
    expect(minimal.pages['overview']?.widgets).toHaveLength(6);
  });
});

// ---- the page ----

const RUNNING = { name: 'goes-hrit', plugin: 'goes', pipeline: 'goes-hrit', source: 'x', satellite: 'goes-19', autostart: true, state: { name: 'Running', reason: null, since: '2026-12-24T04:00:00Z', cause: null }, lastError: null } as const;

/** One hour that loses 20 % of the packets and has a MER 4 dB under the reference. */
const HISTORY = {
  'pipeline.running': { values: [1, 1, 1] },
  'pipeline.locked': { values: [1, 1, 1], mean: 1 },
  'pipeline.packets_received': { values: [0, 400, 800], change: 800 },
  'pipeline.packets_lost': { values: [0, 100, 200], change: 200 },
  'pipeline.mer_db': { values: [5, 5, 5], mean: 5 },
  'pipeline.sync_losses': { values: [0, 0, 0], change: 0 },
};
const LIVE = snapshot([
  measurement('pipeline.running', 1),
  measurement('pipeline.packets_received', 800),
  measurement('pipeline.packets_lost', 200),
  measurement('pipeline.decoding_errors', 650),
  measurement('pipeline.data_errors', 7),
  measurement('general.uptime', 3723, 's'),
]);

const DEFAULTS: UiPreferencesAnswer['defaults'] = { dashboardStyle: 'clean-analytics', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };

function fakeClient(defaults: UiPreferencesAnswer['defaults'] = DEFAULTS): UiPreferencesClient {
  return {
    getUiPreferences: () => Promise.resolve({ revision: 0, updatedAt: null, preferences: null, defaults }),
    saveUiPreferences: () => Promise.resolve({ revision: 1, updatedAt: 'now' }),
  };
}

function setViewport(width: number, height = 900) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: height });
}

async function openPage(options: { service?: PreferencesService; language?: 'en' | 'pt-BR'; idle?: boolean; empty?: boolean } = {}) {
  const mocked = transport({ ...(options.empty === true ? {} : { data: HISTORY, snapshot: LIVE }), content: { getProducts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 1, nextCursor: null })), getAlerts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 6, now: 'x' })), getReceptions: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 30, now: 'x' })) } });
  const pipelines = { api: { getPipelines: () => Promise.resolve({ instances: options.idle === true ? [] : [RUNNING] }) }, socket: { subscribe: () => () => undefined } };
  const page = (
    <DashboardPage
      services={{ api: { getSystemInfo: () => Promise.resolve(sample as SystemInfo) }, socket: { subscribeSystemStatus: () => () => undefined } }}
      monitorServices={mocked.services.monitor}
      processingServices={{ pipelines, monitor: mocked.services.monitor }}
      contentServices={mocked.content}
      historyApi={mocked.services.api}
      recoveryServices={undefined}
    />
  );
  const view = render(
    <TestProviders language={options.language}>
      <MemoryRouter>
        <PermissionsProvider granted={new Set<string>(PERMISSIONS)}>
          {options.service === undefined ? page : <PreferencesContext.Provider value={options.service}>{page}</PreferencesContext.Provider>}
        </PermissionsProvider>
      </MemoryRouter>
    </TestProviders>,
  );
  await screen.findByRole('button', { name: /Edit dashboard|Editar dashboard/ });
  return { view, mocked };
}

async function attached(defaults?: UiPreferencesAnswer['defaults']) {
  const service = new PreferencesService({ client: fakeClient(defaults) });
  await service.attach('ana');
  return service;
}

beforeEach(() => {
  window.localStorage.clear();
  setViewport(1440);
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('the Clean analytics dashboard page', () => {
  it('has the health of the station, the four tabs, the range, Compare and Live, and the choice of the style', async () => {
    await openPage({ service: await attached() });
    const health = await screen.findByRole('region', { name: 'Station health' });
    expect(await within(health).findByText('Receiving, but 1 packet in 5 was lost')).toBeInTheDocument();
    expect(within(health).getByText(/^GOES-19 · up /)).toBeInTheDocument();
    expect(within(health).getByText(/^Proposed score/)).toBeInTheDocument();
    // The reasons, the one that took most points first.
    expect(within(health).getAllByRole('button').map((button) => button.querySelector('b')?.textContent)).toEqual(['Packets lost', 'Little signal margin']);
    expect(within(health).getByText('200 lost, 20 %.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Time range of the dashboard' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Compare' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: 'Live: Pause' })).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Dashboard style' })).toHaveValue('clean-analytics');
    const tabs = within(screen.getByRole('tablist', { name: 'Dashboard pages' })).getAllByRole('tab');
    expect(tabs.map((tab) => tab.textContent)).toEqual(['Overview', 'SDR', 'Processing', 'Storage & system']);
    expect(tabs[0]).toHaveAttribute('aria-selected', 'true');
  });

  it('opens the widget that explains a reason', async () => {
    await openPage({ service: await attached() });
    fireEvent.click(await screen.findByRole('button', { name: /Little signal margin/ }));
    await waitFor(() => {
      expect(screen.getByRole('tab', { name: 'Processing' })).toHaveAttribute('aria-selected', 'true');
    });
    expect(await screen.findByRole('heading', { level: 2, name: 'Signal quality' })).toBeInTheDocument();
  });

  it('gives no score, and says why, on a station that receives nothing', async () => {
    await openPage({ service: await attached(), idle: true, empty: true });
    const health = await screen.findByRole('region', { name: 'Station health' });
    expect(await within(health).findByText('There is no score now')).toBeInTheDocument();
    expect(within(health).getByText('—')).toBeInTheDocument();
    expect(within(health).queryAllByRole('button')).toEqual([]);
  });

  it('joins the decoding and the data errors in the list of the losses', async () => {
    await openPage({ service: await attached() });
    fireEvent.click(screen.getByRole('tab', { name: 'Processing' }));
    const term = await screen.findByText('Decoding and data errors');
    expect(term.nextElementSibling).toHaveTextContent('657');
    expect(screen.queryByText('Data errors')).toBeNull();
  });

  it('moves between the tabs with the arrow keys, Home and End, and each tab shows its own widgets', async () => {
    await openPage({ service: await attached() });
    const list = screen.getByRole('tablist', { name: 'Dashboard pages' });
    const first = within(list).getByRole('tab', { name: 'Overview' });
    first.focus();
    fireEvent.keyDown(first, { key: 'ArrowRight' });
    const receiver = within(list).getByRole('tab', { name: 'SDR' });
    expect(receiver).toHaveAttribute('aria-selected', 'true');
    expect(receiver).toHaveFocus();
    expect(await screen.findByRole('heading', { level: 2, name: 'Carrier offset' })).toBeInTheDocument();
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', receiver.id);
    fireEvent.keyDown(receiver, { key: 'End' });
    expect(within(list).getByRole('tab', { name: 'Storage & system' })).toHaveAttribute('aria-selected', 'true');
    fireEvent.keyDown(within(list).getByRole('tab', { name: 'Storage & system' }), { key: 'Home' });
    expect(within(list).getByRole('tab', { name: 'Overview' })).toHaveAttribute('aria-selected', 'true');
  });

  it.each([
    [1440, 'pc'],
    [820, 'tablet'],
    [390, 'phone'],
  ] as const)('is drawn for the %s px screen as a %s grid with the tabs', async (width, deviceClass) => {
    setViewport(width);
    await openPage({ service: await attached() });
    expect(document.querySelector('.widgets')).toHaveAttribute('data-device', deviceClass);
    const template = document.querySelector<HTMLElement>('.widget-grid')?.style.gridTemplateColumns ?? '';
    expect(Number(/repeat\((\d+)/.exec(template)?.[1] ?? 0)).toBe(deviceClass === 'phone' ? 2 : COLUMNS[deviceClass]);
    expect(screen.getAllByRole('tab')).toHaveLength(4);
  });

  it('writes its own text in Brazilian Portuguese', async () => {
    await openPage({ language: 'pt-BR', service: await attached() });
    expect(screen.getByRole('group', { name: 'Período do dashboard' })).toBeInTheDocument();
    expect(within(screen.getByRole('tablist')).getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['Visão geral', 'SDR', 'Processamento', 'Disco e sistema']);
  });

  it('keeps one range for every tab, and saves it in the layout of style B only', async () => {
    const service = await attached();
    await openPage({ service });
    fireEvent.click(within(screen.getByRole('group', { name: 'Time range of the dashboard' })).getByRole('button', { name: '24 h' }));
    await waitFor(() => {
      const saved = service.getSnapshot().document?.dashboards?.['clean-analytics'] as { pages: Record<string, { settings: { range: string } }> } | undefined;
      expect(Object.keys(saved?.pages ?? {}).sort()).toEqual([...PAGES].sort());
      for (const id of PAGES) expect(saved?.pages[id]?.settings.range, id).toBe('24h');
    });
    expect(service.getSnapshot().document?.dashboards?.['widgets-story']).toBeUndefined();
    fireEvent.click(screen.getByRole('tab', { name: 'Storage & system' }));
    expect(within(screen.getByRole('group', { name: 'Time range of the dashboard' })).getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('compares every chart of every tab with the period before, and does not offer it for 7 days', async () => {
    const service = await attached();
    const { mocked } = await openPage({ service });
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    await waitFor(() => {
      const saved = service.getSnapshot().document?.dashboards?.['clean-analytics'] as { pages: Record<string, { settings: { compare?: boolean } }> } | undefined;
      for (const id of PAGES) expect(saved?.pages[id]?.settings.compare, id).toBe(true);
    });
    expect(screen.getByRole('button', { name: 'Compare' })).toHaveAttribute('aria-pressed', 'true');
    await waitFor(() => {
      expect(mocked.queries.some((query) => query.range === '6h' && query.compare === true)).toBe(true);
    });
    fireEvent.click(within(screen.getByRole('group', { name: 'Time range of the dashboard' })).getByRole('button', { name: '7 d' }));
    expect(screen.getByRole('button', { name: 'Compare' })).toBeDisabled();
  });

  it('holds the figures while it is paused, and says so', async () => {
    await openPage({ service: await attached() });
    fireEvent.click(screen.getByRole('button', { name: 'Live: Pause' }));
    expect(screen.getByRole('button', { name: 'Resume' })).toBeInTheDocument();
    expect(document.querySelector('.analytics-status [role="status"]')).not.toBeEmptyDOMElement();
  });

  it('draws style D with its own layout when the choice is the default style', async () => {
    await openPage({ service: await attached({ ...DEFAULTS, dashboardStyle: 'widgets-story' }) });
    expect(screen.queryByRole('tablist')).toBeNull();
    expect(await screen.findByRole('heading', { level: 2, name: /Station|station/ })).toBeInTheDocument();
  });
});
