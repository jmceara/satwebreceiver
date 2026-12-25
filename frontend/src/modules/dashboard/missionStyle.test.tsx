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
import { gridOf } from '../../shared/widgets/layout';
import { isDrawn, visibilityOf, UNKNOWN_SIZE } from '../../shared/widgets/registry';
import { COLUMNS, DEVICE_CLASSES, type DeviceClass, type PageLayout } from '../../shared/widgets/types';
import { WIDGET_REGISTRY } from './catalogue';
import { DashboardPage } from './DashboardPage';
import { DASHBOARD_STYLES_DATA } from './styles';
import { measurement, snapshot, transport } from './widgets/historyTesting';

vi.mock('uplot', async () => (await import('./widgets/historyTesting')).fakeUplot([]));

const found = DASHBOARD_STYLES_DATA['mission-control'];
if (found === undefined) throw new Error('Style A is missing');
const MISSION = found;

const pageOf = (preset: DashboardPreset): PageLayout => {
  const page = MISSION.presets[preset]['main'];
  if (page === undefined) throw new Error(`No page in ${preset}`);
  return page;
};
const sizeOfPage = (page: PageLayout) => {
  const types = new Map(page.widgets.map((widget) => [widget.id, widget.type]));
  return (id: string, target: DeviceClass) => (WIDGET_REGISTRY.get(types.get(id) ?? '')?.sizes ?? UNKNOWN_SIZE)[target];
};

describe('the definition of style A (mission-control)', () => {
  it('has one dense page, with the status and the key figures above the bar', () => {
    expect(MISSION.pages.map((entry) => entry.id)).toEqual(['main']);
    expect(MISSION.chrome).toEqual({ mission: true, range: true, top: ['status-strip', 'key-figures'] });
    expect(MISSION.defaultDensity).toBe('compact');
  });

  it('has the widgets of the approved mockup, in its order', () => {
    expect(pageOf('owner').widgets.map((widget) => widget.id)).toEqual(['status', 'figures', 'steps', 'chart-signal', 'events', 'chart-packets', 'chart-images', 'chart-host', 'chart-frames', 'metrics']);
  });

  it.each(DASHBOARD_PRESETS)('the %s preset uses types the product has, all drawn for a person who may see the station', (preset) => {
    const { widgets } = pageOf(preset);
    expect(new Set(widgets.map((widget) => widget.id)).size).toBe(widgets.length);
    for (const widget of widgets) {
      const definition = WIDGET_REGISTRY.get(widget.type);
      expect(definition?.availability(), widget.type).toBe('available');
      expect(isDrawn(visibilityOf(definition, { can: () => true })), widget.type).toBe(true);
    }
  });

  it.each(DASHBOARD_PRESETS.flatMap((preset) => DEVICE_CLASSES.map((target) => [preset, target] as const)))('the %s preset places every widget inside the columns of the %s, none over another', (preset, target) => {
    const page = pageOf(preset);
    const places = gridOf(page, target, sizeOfPage(page));
    expect(places.map((place) => place.id).sort()).toEqual(page.widgets.map((widget) => widget.id).sort());
    for (const place of places) {
      expect(place.x + place.w).toBeLessThanOrEqual(COLUMNS[target]);
      for (const other of places) {
        if (other.id === place.id) continue;
        const apart = place.x + place.w <= other.x || other.x + other.w <= place.x || place.y + place.h <= other.y || other.y + other.h <= place.y;
        expect(apart, `${place.id} and ${other.id}`).toBe(true);
      }
    }
  });

  // The station refuses a layout with a lower widget (preferences.invalid): the first edit of such a preset could not be saved.
  it('keeps every place of every built-in style within the heights the station accepts', () => {
    for (const style of Object.values(DASHBOARD_STYLES_DATA)) {
      for (const pages of Object.values(style.presets)) {
        for (const page of Object.values(pages)) {
          for (const place of DEVICE_CLASSES.flatMap((target) => page.grids[target] ?? [])) {
            expect(place.h, `${style.id} ${place.id}`).toBeGreaterThanOrEqual(2);
            expect(place.h, `${style.id} ${place.id}`).toBeLessThanOrEqual(12);
          }
        }
      }
    }
  });
});

// ---- the page ----

const RUNNING = { name: 'goes-hrit', plugin: 'goes', pipeline: 'goes-hrit', source: 'x', satellite: 'goes-19', autostart: true, state: { name: 'Running', reason: null, since: '2026-12-24T04:00:00Z', cause: null }, lastError: null } as const;

/** One hour that loses 20 % of the packets and has a MER 4 dB under the reference. */
const start = Date.parse('2026-12-24T10:20:00Z') / 1000;
const HISTORY = {
  'pipeline.running': { start, values: [1, 1, 1] },
  'pipeline.locked': { start, values: [1, 1, 1], mean: 1 },
  'pipeline.packets_received': { start, values: [0, 400, 800], change: 800 },
  'pipeline.packets_lost': { start, values: [0, 100, 200], change: 200 },
  'pipeline.mer_db': { start, values: [5, 5, 5], mean: 5 },
  'pipeline.sync_losses': { start, values: [0, 0, 2], change: 2 },
  'pipeline.snr_db': { start, values: [5, 5, 6], mean: 5.3 },
  'pipeline.signal_level_dbfs': { start, values: [-22, -22, -22], mean: -22 },
  'cpu.usage_percent': { start, values: [10, 11, 12], mean: 11 },
};
const LIVE = snapshot([
  measurement('pipeline.running', 1),
  measurement('pipeline.packets_received', 800),
  measurement('pipeline.packets_lost', 200),
  measurement('pipeline.decoding_errors', 650),
  measurement('pipeline.data_errors', 7),
  measurement('general.uptime', 3723, 's'),
]);

const DEFAULTS: UiPreferencesAnswer['defaults'] = { dashboardStyle: 'mission-control', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };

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

describe('the Mission control dashboard page', () => {
  it('has the title, the status and the key figures, then the bar and the overview every chart follows', async () => {
    await openPage({ service: await attached() });
    expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    expect(await screen.findByText('GOES-19')).toBeInTheDocument();
    expect(await screen.findByText('Packet loss, now')).toBeInTheDocument();
    const [top, bar, overview, grid] = ['.widget-top', '.mission-bar', '.mission-overview', '.widget-grid:not(.widget-top)'].map((selector) => document.querySelector(selector));
    for (const [before, after] of [[top, bar], [bar, overview], [overview, grid]] as const) {
      expect((before as Element).compareDocumentPosition(after as Element) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
    expect([...(top as Element).querySelectorAll('[data-widget-id]')].map((element) => element.getAttribute('data-widget-id'))).toEqual(['status', 'figures']);
    for (const name of ['Pipeline health', 'Signal quality', 'Recent events', 'Packets', 'Images received', 'Host load', 'Frames and corrections']) {
      expect(await screen.findByRole('heading', { level: 2, name })).toBeInTheDocument();
    }
    expect(document.querySelector('.widgets')).toHaveAttribute('data-density', 'compact');
  });

  it('puts every widget in one grid while the dashboard is edited', async () => {
    await openPage({ service: await attached() });
    fireEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    expect(document.querySelector('.widget-top')).toBeNull();
    expect(document.querySelectorAll('.widget-grid [data-widget-id]')).toHaveLength(pageOf('owner').widgets.length);
  });

  it('zooms every chart to an event of the log, and shows the whole range again', async () => {
    await openPage({ service: await attached() });
    const lost = await screen.findByRole('button', { name: /Frame lock lost 2 times/ });
    expect(screen.queryByRole('button', { name: 'Reset zoom' })).toBeNull();
    fireEvent.click(lost);
    const reset = await screen.findByRole('button', { name: 'Reset zoom' });
    expect(document.querySelector('.overview-window')).not.toHaveAttribute('data-full');
    fireEvent.click(reset);
    expect(document.querySelector('.overview-window')).toHaveAttribute('data-full');
  });

  it('forgets the zoom when the range of the page changes', async () => {
    await openPage({ service: await attached() });
    fireEvent.click(screen.getByRole('button', { name: 'Zoom in' }));
    expect(await screen.findByRole('button', { name: 'Reset zoom' })).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('group', { name: 'Time range of the dashboard' })).getByRole('button', { name: '24 h' }));
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'Reset zoom' })).toBeNull();
    });
  });

  it('filters the log by its topic', async () => {
    await openPage({ service: await attached() });
    await screen.findByRole('button', { name: /Frame lock lost/ });
    fireEvent.click(within(screen.getByRole('group', { name: /event/i })).getByRole('button', { name: 'Images' }));
    expect(screen.queryByRole('button', { name: /Frame lock lost/ })).toBeNull();
    expect(screen.getByText(/No event of this kind/)).toBeInTheDocument();
  });

  it('says what is missing on a station that receives nothing, and makes up no figure', async () => {
    await openPage({ service: await attached(), idle: true, empty: true });
    expect(await screen.findByText('No pipeline')).toBeInTheDocument();
    expect(screen.queryByText('Locked')).toBeNull();
  });

  it.each([
    [1440, 'pc'],
    [820, 'tablet'],
    [390, 'phone'],
  ] as const)('is drawn for the %s px screen as a %s grid', async (width, deviceClass) => {
    setViewport(width);
    await openPage({ service: await attached() });
    expect(document.querySelector('.widgets')).toHaveAttribute('data-device', deviceClass);
  });

  it('writes its own text in Brazilian Portuguese', async () => {
    await openPage({ language: 'pt-BR', service: await attached() });
    expect(await screen.findByRole('heading', { level: 2, name: 'Qualidade do sinal' })).toBeInTheDocument();
    expect(await screen.findByText('Perda de pacotes')).toBeInTheDocument();
  });
});
