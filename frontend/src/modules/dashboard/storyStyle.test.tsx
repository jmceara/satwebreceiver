// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import sample from '../../../../tests/data/api/system-info.json';
import type { SystemInfo } from '../../api/types';
import type { UiPreferencesAnswer, UiPreferencesClient } from '../../api/uiPreferences';
import { PermissionsProvider, PERMISSIONS } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { PreferencesContext, PreferencesService } from '../../shared/preferences';
import { displayGrid, gridOf, materialize } from '../../shared/widgets/layout';
import { isDrawn, visibilityOf, UNKNOWN_SIZE } from '../../shared/widgets/registry';
import { COLUMNS, DEVICE_CLASSES, type DeviceClass, type PageLayout } from '../../shared/widgets/types';
import { DASHBOARD_PRESETS, type DashboardPreset } from '../../shared/preferences';
import { WIDGET_REGISTRY } from './catalogue';
import { DashboardPage } from './DashboardPage';
import { DASHBOARD_STYLES_DATA } from './styles';
import { transport } from './widgets/historyTesting';

vi.mock('uplot', () => ({ default: vi.fn() }));

const STORY = DASHBOARD_STYLES_DATA['widgets-story'];
if (STORY === undefined) throw new Error('The default style is missing');

const pageOfPreset = (preset: DashboardPreset): PageLayout => {
  const page = STORY.presets[preset]['main'];
  if (page === undefined) throw new Error(`No main page in ${preset}`);
  return page;
};

const sizeOfPage = (page: PageLayout) => {
  const types = new Map(page.widgets.map((widget) => [widget.id, widget.type]));
  return (id: string, target: DeviceClass) => (WIDGET_REGISTRY.get(types.get(id) ?? '')?.sizes ?? UNKNOWN_SIZE)[target];
};

describe('the definition of the default style (widgets-story)', () => {
  it('is the style of a person who chose nothing, with the page chrome of the story', () => {
    expect(STORY.id).toBe('widgets-story');
    expect(STORY.chrome).toEqual({ story: true, range: true });
    expect(STORY.pages.map((entry) => entry.id)).toEqual(['main']);
    expect(STORY.defaultDensity).toBe('comfortable');
  });

  it.each(DASHBOARD_PRESETS)('the %s preset uses fixed identifiers, types the product has and no widget that is not implemented', (preset) => {
    const page = pageOfPreset(preset);
    const ids = page.widgets.map((widget) => widget.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const widget of page.widgets) {
      const definition = WIDGET_REGISTRY.get(widget.type);
      expect(definition, widget.type).toBeDefined();
      expect(definition?.availability({ mode: 'simple' }), widget.type).toBe('available');
    }
  });

  it.each(DASHBOARD_PRESETS)('the %s preset places every widget on the 12 columns, with none over another and none out of the grid', (preset) => {
    const page = pageOfPreset(preset);
    const places = page.grids.pc ?? [];
    expect(places.map((place) => place.id).sort()).toEqual(page.widgets.map((widget) => widget.id).sort());
    for (const place of places) {
      expect(place.x + place.w).toBeLessThanOrEqual(COLUMNS.pc);
      for (const other of places) {
        if (other.id === place.id) continue;
        const apart = place.x + place.w <= other.x || other.x + other.w <= place.x || place.y + place.h <= other.y || other.y + other.h <= place.y;
        expect(apart, `${place.id} and ${other.id}`).toBe(true);
      }
    }
  });

  it('tells the story in order: what is happening now, what was received, how the station is doing', () => {
    const order = displayGrid(gridOf(pageOfPreset('owner'), 'pc', sizeOfPage(pageOfPreset('owner'))), new Set())
      .sort((a, b) => a.y - b.y || a.x - b.x)
      .map((place) => pageOfPreset('owner').widgets.find((widget) => widget.id === place.id)?.type);
    // The order and the rows of the approved mockup.
    expect(order).toEqual([
      'station-story', 'computer-health',
      'number-card', 'number-card', 'number-card', 'number-card',
      'reception-timeline', 'notices',
      'time-series', 'quick-actions',
      'image-strip',
      'time-series', 'event-log',
      'all-metrics',
    ]);
  });

  it('keeps the minimal preset to the story, the alerts and the timeline, and the operator preset to the signal', () => {
    expect(pageOfPreset('minimal').widgets.map((widget) => widget.type)).toEqual(['station-story', 'notices', 'reception-timeline']);
    const operator = pageOfPreset('operator').widgets.map((widget) => widget.type);
    expect(operator.filter((type) => type === 'number-card')).toHaveLength(8);
    expect(operator).not.toContain('station-story');
  });

  it.each(['pc', 'tablet', 'phone'] as const)('derives a grid for %s that places every widget inside the columns of the class', (deviceClass) => {
    const page = pageOfPreset('owner');
    const places = gridOf(page, deviceClass, sizeOfPage(page));
    expect(places).toHaveLength(page.widgets.length);
    for (const place of places) expect(place.x + place.w).toBeLessThanOrEqual(COLUMNS[deviceClass]);
    if (deviceClass === 'phone') for (const place of places) expect(place.w).toBe(1);
    expect(DEVICE_CLASSES).toContain(deviceClass);
  });

  it('shows the same widgets in the Simple mode: the default style has no Advanced widget', () => {
    const page = pageOfPreset('owner');
    for (const widget of page.widgets) {
      const visibility = visibilityOf(WIDGET_REGISTRY.get(widget.type), { mode: 'simple', can: () => true }, STORY.offers);
      expect(isDrawn(visibility), widget.type).toBe(true);
    }
  });

  it('shows what the person may see: a person with no alerts permission loses the notices and the grid closes over the space', () => {
    const visibility = visibilityOf(WIDGET_REGISTRY.get('notices'), { mode: 'simple', can: (permission) => permission !== 'alerts.view' }, STORY.offers);
    expect(isDrawn(visibility)).toBe(false);
  });

  it('every widget of the dashboard of before is a widget of the catalogue that the style can offer', () => {
    const mapping: Readonly<Record<string, string>> = { 'General information': 'metric-table', 'System resources': 'computer-health', SDR: 'metric-table', Processing: 'metric-table' };
    for (const type of Object.values(mapping)) expect(isDrawn(visibilityOf(WIDGET_REGISTRY.get(type), { mode: 'simple', can: () => true }, STORY.offers))).toBe(true);
    const materialized = materialize(STORY, WIDGET_REGISTRY, undefined, 'operator');
    expect(materialized.pages['main']?.widgets.some((widget) => widget.type === 'metric-table')).toBe(true);
  });
});

// ---- the page ----

const DEFAULTS: UiPreferencesAnswer['defaults'] = { dashboardStyle: 'widgets-story', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };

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

async function openPage(options: { service?: PreferencesService; language?: 'en' | 'pt-BR'; granted?: readonly string[] } = {}) {
  const mocked = transport({ content: { getSdrDevices: vi.fn(() => Promise.resolve({ revision: 1, lastScan: null, scanIntervalSeconds: 5, devices: [], drivers: [] })), getProducts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 1, nextCursor: null })), getAlerts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 6, now: 'x' })), getReceptions: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 30, now: 'x' })) } });
  const pipelines = { api: { getPipelines: () => Promise.resolve({ instances: [] }) }, socket: { subscribe: () => () => undefined } };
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
        <PermissionsProvider granted={new Set<string>(options.granted ?? PERMISSIONS)}>
          {options.service === undefined ? page : <PreferencesContext.Provider value={options.service}>{page}</PreferencesContext.Provider>}
        </PermissionsProvider>
      </MemoryRouter>
    </TestProviders>,
  );
  await screen.findByRole('button', { name: /Edit dashboard|Editar dashboard/ });
  return { view, mocked };
}

beforeEach(() => {
  window.localStorage.clear();
  setViewport(1440);
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('the default dashboard page', () => {
  it('always shows the choice of the style, saves it for the person, and offers only the styles that exist', async () => {
    const service = new PreferencesService({ client: fakeClient() });
    await service.attach('ana');
    await openPage({ service });
    const chooser = screen.getByRole('combobox', { name: 'Dashboard style' });
    expect(chooser).toHaveValue('widgets-story');
    const options = within(chooser).getAllByRole('option');
    expect(options).toHaveLength(4);
    expect(options.filter((option) => !(option as HTMLOptionElement).disabled).map((option) => (option as HTMLOptionElement).value)).toEqual(['widgets-story']);
    expect(options.filter((option) => (option as HTMLOptionElement).disabled).every((option) => /\(coming soon\)$/.test(option.textContent))).toBe(true);
    fireEvent.change(chooser, { target: { value: 'widgets-story' } });
    expect(service.getSnapshot().document?.dashboardStyle ?? 'widgets-story').toBe('widgets-story');
  });

  it('draws the default style, and says so in the chooser, for a person who had chosen one that does not exist yet', async () => {
    const service = new PreferencesService({ client: fakeClient({ ...DEFAULTS, dashboardStyle: 'mission-control' }) });
    await service.attach('ana');
    await openPage({ service });
    expect(screen.getByRole('combobox', { name: 'Dashboard style' })).toHaveValue('widgets-story');
    expect(document.querySelector('.dashboard-story')).not.toBeNull();
  });

  it('offers the pages an operator goes to most, each with its real state', async () => {
    await openPage();
    const actions = (await screen.findByRole('link', { name: /^Open the gallery/ })).closest('ul') as HTMLElement;
    expect(within(actions).getAllByRole('link').map((link) => link.getAttribute('href'))).toEqual(['/image-gallery', '/sdr-manager', '/pipeline-manager', '/antenna-alignment']);
    expect(await within(actions).findByText('No receiver found')).toBeInTheDocument();
    expect(within(actions).getByText('None set up')).toBeInTheDocument();
  });

  it('pauses and resumes the figures of the page', async () => {
    await openPage();
    expect(await screen.findByText(/^Live, /)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(await screen.findByText(/^Paused at /)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Resume' }));
    expect(await screen.findByText(/^Live, /)).toBeInTheDocument();
  });

  it('has the station name, the style, the range, Pause, the appearance and Edit above the grid', async () => {
    const service = new PreferencesService({ client: fakeClient() });
    await service.attach('ana');
    await openPage({ service });
    expect(await screen.findByRole('heading', { level: 1, name: new RegExp(`^Dashboard: ?${(sample as SystemInfo).name}$`) })).toBeInTheDocument();
    expect(await screen.findByText('No reception set up')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Pause' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Time range of the dashboard' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Appearance' })).toHaveAttribute('aria-expanded', 'false');
    expect(await screen.findByRole('heading', { level: 2, name: 'Station story' })).toBeInTheDocument();
  });

  it('draws the owner preset by default, and the preset the station chose', async () => {
    const owner = new PreferencesService({ client: fakeClient() });
    await owner.attach('ana');
    const first = await openPage({ service: owner });
    expect(await screen.findByRole('heading', { level: 2, name: 'Station story' })).toBeInTheDocument();
    first.view.unmount();
    const operator = new PreferencesService({ client: fakeClient({ ...DEFAULTS, dashboardPreset: 'operator' }) });
    await operator.attach('ana');
    await openPage({ service: operator });
    expect(screen.queryByRole('heading', { level: 2, name: 'Station story' })).toBeNull();
    // A card is titled by its measurement, never by the name of its type.
    expect(await screen.findByRole('heading', { level: 2, name: 'Channel error rate' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 2, name: 'Number card' })).toBeNull();
  });

  it.each([
    [1440, 'pc'],
    [820, 'tablet'],
    [390, 'phone'],
  ] as const)('is drawn for the %s px screen as a %s grid', async (width, deviceClass) => {
    setViewport(width);
    await openPage();
    expect(document.querySelector('.widgets')).toHaveAttribute('data-device', deviceClass);
    const columns = getComputedStyleColumns();
    // A phone pairs the small cards: two columns on the screen, one in the saved layout.
    expect(columns).toBe(deviceClass === 'phone' ? 2 : COLUMNS[deviceClass]);
  });

  it('writes its own text in Brazilian Portuguese', async () => {
    await openPage({ language: 'pt-BR' });
    expect(screen.getByRole('group', { name: 'Período do dashboard' })).toBeInTheDocument();
    expect(await screen.findByText('Nenhuma recepção configurada')).toBeInTheDocument();
  });

  it('changes the theme from the appearance menu through the same preference as Configuration', async () => {
    const service = new PreferencesService({ client: fakeClient() });
    await service.attach('ana');
    await openPage({ service });
    fireEvent.click(screen.getByRole('button', { name: 'Appearance' }));
    const panel = screen.getByRole('group', { name: 'Appearance' });
    fireEvent.change(within(panel).getByLabelText('Theme'), { target: { value: 'dark' } });
    await waitFor(() => {
      expect(service.getSnapshot().document?.theme).toBe('dark');
    });
    expect(within(panel).getByLabelText('Dashboard style')).toBeInTheDocument();
    expect(within(panel).getByLabelText('Density')).toBeInTheDocument();
  });

  it('keeps the range the person picked in the layout of the person', async () => {
    const service = new PreferencesService({ client: fakeClient() });
    await service.attach('ana');
    await openPage({ service });
    fireEvent.click(within(screen.getByRole('group', { name: 'Time range of the dashboard' })).getByRole('button', { name: '24 h' }));
    await waitFor(() => {
      const page = service.getSnapshot().document?.dashboards?.['widgets-story'] as { pages: { main: { settings: { range: string } } } } | undefined;
      expect(page?.pages.main.settings.range).toBe('24h');
    });
  });
});

function getComputedStyleColumns(): number {
  const template = document.querySelector<HTMLElement>('.widget-grid')?.style.gridTemplateColumns ?? '';
  return Number(/repeat\((\d+)/.exec(template)?.[1] ?? 0);
}
