// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { PermissionsProvider, PERMISSIONS } from '../../../app/permissions';
import type { UiPreferencesClient } from '../../../api/uiPreferences';
import { PreferencesContext, PreferencesService } from '../../../shared/preferences';
import { DashboardEngine } from '../../../shared/widgets/DashboardEngine';
import type { DashboardStyleDefinition } from '../../../shared/widgets/types';
import { TestProviders } from '../../../test/providers';
import { WIDGET_REGISTRY } from '../catalogue';
import AllMetricsWidget, { sortRows } from './AllMetricsWidget';
import { expectAccessibleInBothThemesOf, measurement, renderWidget, snapshot, transport } from './historyTesting';

vi.mock('uplot', () => ({ default: vi.fn() }));

const DATA = {
  'pipeline.mer_db': { values: [8, 9, 10] },
  'pipeline.packets_received': { values: [10, 20, 30], change: 20 },
  'cpu.usage_percent': { values: [50, 60, 70] },
  'general.uptime': { values: [1000, 1060, 1120] },
};
const SNAPSHOT = snapshot([measurement('pipeline.mer_db', 10, 'dB'), measurement('cpu.usage_percent', 85, 'percent', { warning: 80, error: 90 })]);

const table = () => <AllMetricsWidget />;
/** The table is behind a closed row. */
const open = async () => {
  fireEvent.click(await screen.findByRole('button', { name: /^All metrics/ }));
};

beforeEach(() => {
  window.localStorage.clear();
});

describe('All metrics', () => {
  it('is a closed row that says how many figures there are and asks for no history until it is opened', async () => {
    const mocked = transport({ data: DATA, snapshot: SNAPSHOT });
    renderWidget(table(), mocked);
    const button = await screen.findByRole('button', { name: /^All metrics/ });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    expect(button).toHaveTextContent('10 figures');
    expect(screen.queryByRole('table')).toBeNull();
    expect(mocked.queries).toHaveLength(0);
  });

  it('lists every series the station keeps with the value now, the trend and the minimum and maximum of the range, in one batch', async () => {
    const mocked = transport({ data: DATA, snapshot: SNAPSHOT });
    renderWidget(table(), mocked);
    await open();
    const rows = await screen.findAllByRole('row');
    expect(rows).toHaveLength(11);
    await waitFor(() => {
      expect(mocked.queries).toHaveLength(1);
    });
    expect(mocked.queries[0]).toMatchObject({ range: '6h', maxPoints: 12 });
    const mer = await screen.findByRole('row', { name: /Signal quality \(MER\).*8 dB/ });
    expect(within(mer).getAllByText('10 dB')).toHaveLength(2);
    expect(within(mer).getByText('Rising')).toBeInTheDocument();
    expect(within(mer).getByText('8 dB')).toBeInTheDocument();
    expect(screen.getByText('10 of 10 measurements, range 6 h')).toBeInTheDocument();
  });

  it('marks a value over a threshold in words and leaves the others plain', async () => {
    renderWidget(table(), transport({ data: DATA, snapshot: SNAPSHOT }));
    await open();
    const cpu = await screen.findByRole('row', { name: /Processor use/ });
    expect(within(cpu).getByText('Warning')).toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /Signal quality/ })).queryByText('Warning')).toBeNull();
  });

  it('searches by name and by label', async () => {
    const user = userEvent.setup();
    renderWidget(table(), transport({ data: DATA, snapshot: SNAPSHOT }));
    await open();
    await screen.findAllByRole('row');
    await user.type(screen.getByRole('searchbox', { name: 'Search the measurements' }), 'packets');
    expect(screen.getAllByRole('row')).toHaveLength(3);
    await user.clear(screen.getByRole('searchbox'));
    await user.type(screen.getByRole('searchbox'), 'zzz');
    expect(screen.getByText('No measurement matches the search.')).toBeInTheDocument();
  });

  it('sorts by a column and says which way', async () => {
    const user = userEvent.setup();
    renderWidget(table(), transport({ data: DATA, snapshot: SNAPSHOT }));
    await open();
    await screen.findAllByRole('row');
    const header = screen.getByRole('columnheader', { name: 'Now' });
    await user.click(within(header).getByRole('button'));
    expect(header).toHaveAttribute('aria-sort', 'ascending');
    await user.click(within(header).getByRole('button'));
    expect(header).toHaveAttribute('aria-sort', 'descending');
    const first = screen.getAllByRole('row')[1] as HTMLElement;
    // Descending by the number of each row, whatever its unit: the uptime in seconds is the largest.
    expect(first).toHaveTextContent('Uptime');
  });

  it('is accessible in both themes', async () => {
    const { container } = renderWidget(table(), transport({ data: DATA, snapshot: SNAPSHOT }));
    await open();
    await screen.findAllByRole('row');
    await expectAccessibleInBothThemesOf(container);
  });
});

describe('sortRows', () => {
  const row = (label: string, value: number | null) => ({ info: { name: label, unit: '', kind: 'gauge' as const, provenance: 'measured', thresholds: null, oldest: null }, label, value, min: null, max: null, trend: null, change: null });
  it('puts a row without the value last in either direction', () => {
    const rows = [row('b', null), row('a', 2), row('c', 1)];
    expect(sortRows(rows, 'value', 'ascending').map((entry) => entry.label)).toEqual(['c', 'a', 'b']);
    expect(sortRows(rows, 'value', 'descending').map((entry) => entry.label)).toEqual(['a', 'c', 'b']);
  });
});

// ---- pins persist through the preference service ----

const DEFAULTS = { dashboardStyle: 'widgets-story', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };

function fakeServer() {
  const server = { revision: 0, preferences: null as Record<string, unknown> | null, puts: [] as Record<string, unknown>[] };
  const client: UiPreferencesClient = {
    getUiPreferences: () => Promise.resolve({ revision: server.revision, updatedAt: null, preferences: server.preferences, defaults: DEFAULTS }),
    saveUiPreferences: (document, revision) => {
      server.puts.push(document as Record<string, unknown>);
      server.revision = revision + 1;
      server.preferences = document as Record<string, unknown>;
      return Promise.resolve({ revision: server.revision, updatedAt: 'now' });
    },
  };
  return { server, client };
}

const STYLE: DashboardStyleDefinition = {
  id: 'widgets-story',
  titleKey: 'preferences.dashboardStyle.value.widgets-story',
  pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
  defaultDensity: 'comfortable',
  presets: {
    owner: { main: { widgets: [{ id: 'm1', type: 'all-metrics', version: 1, options: {} }], grids: { pc: [{ id: 'm1', x: 0, y: 0, w: 12, h: 8 }], tablet: null, phone: null } } },
    operator: { main: { widgets: [], grids: { pc: [] } } },
    minimal: { main: { widgets: [], grids: { pc: [] } } },
  },
};

describe('pinning a measurement to the dashboard', () => {
  it('adds a number card, saves the layout of the person and shows the pin as pressed', async () => {
    const user = userEvent.setup();
    const { server, client } = fakeServer();
    const service = new PreferencesService({ client });
    await service.attach('ana');
    const mocked = transport({ data: DATA, snapshot: SNAPSHOT });
    const { PageDataProvider } = await import('../data/PageData');
    const { WidgetServicesContext } = await import('./services');
    render(
      <TestProviders mode="advanced">
        <MemoryRouter>
          <PermissionsProvider granted={new Set<string>(PERMISSIONS)}>
            <PreferencesContext.Provider value={service}>
              <WidgetServicesContext.Provider value={{ content: mocked.content } as never}>
                <PageDataProvider services={mocked.services}>
                  <DashboardEngine style={STYLE} registry={WIDGET_REGISTRY} />
                </PageDataProvider>
              </WidgetServicesContext.Provider>
            </PreferencesContext.Provider>
          </PermissionsProvider>
        </MemoryRouter>
      </TestProviders>,
    );
    await open();
    const pin = await screen.findByRole('button', { name: 'Pin Signal quality (MER) to the dashboard as a number card' });
    expect(pin).toHaveAttribute('aria-pressed', 'false');
    await user.click(pin);
    await waitFor(() => {
      expect(server.puts).toHaveLength(1);
    });
    const saved = JSON.stringify(server.puts[0]);
    expect(saved).toContain('"type":"number-card"');
    expect(saved).toContain('"series":"pipeline.mer_db"');
    expect(await screen.findByRole('button', { name: 'Remove the number card of Signal quality (MER)' })).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Remove the number card of Signal quality (MER)' }));
    await waitFor(() => {
      expect(server.puts).toHaveLength(2);
    });
    expect(JSON.stringify(server.puts[1])).not.toContain('"type":"number-card"');
  });
});
