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
import AllMetricsWidget from './AllMetricsWidget';
import { expectAccessibleInBothThemesOf, measurement, renderWidget, snapshot, transport } from './historyTesting';

vi.mock('uplot', () => ({ default: vi.fn() }));

const DATA = {
  'pipeline.mer_db': { values: [8, 9, 10] },
  'pipeline.packets_received': { values: [10, 20, 30], change: 20 },
  'cpu.usage_percent': { values: [50, 60, 70] },
  'general.uptime': { values: [1000, 1060, 1120] },
};
const SNAPSHOT = snapshot([
  measurement('pipeline.mer_db', 10, 'dB'),
  measurement('cpu.usage_percent', 85, 'percent', { warning: 80, error: 90 }),
  measurement('cpu.core0_percent', 12, 'percent'),
  measurement('pipeline.packets_received', 30),
  measurement('pipeline.locked', 1),
  measurement('pipeline.carrier_offset_hz', null, 'Hz'),
  measurement('pipeline.snr_db', 5.4, 'dB'),
  { ...measurement('general.state', 0, 'text'), value: 'Running' },
  measurement('general.uptime', 60, 's'),
]);

const table = () => <AllMetricsWidget />;
/** The table is behind a closed row. */
const open = async () => {
  fireEvent.click(await screen.findByRole('button', { name: /^All metrics/ }));
};

beforeEach(() => {
  window.localStorage.clear();
});

describe('All metrics', () => {
  it('is a closed row that says how many figures there are, in how many groups', async () => {
    const mocked = transport({ data: DATA, snapshot: SNAPSHOT });
    renderWidget(table(), mocked);
    const button = await screen.findByRole('button', { name: /^All metrics/ });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    await waitFor(() => {
      expect(button).toHaveTextContent('8 figures in 4 groups');
    });
    expect(screen.queryByRole('table')).toBeNull();
    expect(mocked.queries).toHaveLength(0);
  });

  it('opens to every figure in the four groups, each value as the page writes it, without asking for a history', async () => {
    const mocked = transport({ data: DATA, snapshot: SNAPSHOT });
    renderWidget(table(), mocked);
    await open();
    expect((await screen.findAllByRole('heading', { level: 4 })).map((heading) => heading.textContent)).toEqual(['General information', 'System resources', 'SDR', 'Processing']);
    expect(screen.getByRole('row', { name: /^System state Running/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^MER 10 dB/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^SNR \(estimated\) 5\.4 dB/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^Locked Yes/ })).toBeInTheDocument();
    // A value the station does not have is a dash, never zero.
    expect(screen.getByRole('row', { name: /^Carrier offset —/ })).toBeInTheDocument();
    expect(screen.queryByText(/core0/)).toBeNull();
    expect(mocked.queries).toHaveLength(0);
  });

  it('shows the settings the receiver reports with the figures of the SDR', async () => {
    const mocked = transport({
      snapshot: SNAPSHOT,
      content: {
        getSdrDevices: vi.fn(() => Promise.resolve({ devices: [{ id: 'airspy:1', manufacturer: 'Airspy', model: 'Airspy Mini', detected: true, availability: { lifecycle: 'streaming' } }] })) as never,
      },
    });
    const getSdrDeviceStatus = vi.fn(() => Promise.resolve({ device: 'airspy:1', settings: { frequencyHz: 1_694_100_000, sampleRateSps: 3_000_000, gain: { preset: 'Linearity', index: 21 }, agc: { mode: null } }, biasTee: { enabled: true } }));
    renderWidget(table(), mocked, { extra: { sdr: { api: { getSdrDeviceStatus } } as never } });
    await open();
    expect(await screen.findByRole('row', { name: /^Receiver Airspy Mini/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^Frequency 1,694,100,000 Hz/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^Gain Linearity 21/ })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /^Bias-T On/ })).toBeInTheDocument();
  });

  it('marks a value over a threshold in words and leaves the others plain', async () => {
    renderWidget(table(), transport({ data: DATA, snapshot: SNAPSHOT }));
    await open();
    expect(within(await screen.findByRole('row', { name: /^CPU/ })).getByText('Warning')).toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /^MER/ })).queryByText('Warning')).toBeNull();
  });

  it('searches by label, by group and by the name of the measurement', async () => {
    const user = userEvent.setup();
    renderWidget(table(), transport({ data: DATA, snapshot: SNAPSHOT }));
    await open();
    const search = await screen.findByRole('searchbox', { name: 'Search the measurements' });
    const names = () => screen.queryAllByRole('rowheader').map((cell) => cell.textContent);
    await user.type(search, 'packets');
    expect(names()).toEqual(['Packets received']);
    expect(screen.getByRole('button', { name: /^All metrics/ })).toHaveTextContent('1 of 8 shown');
    await user.clear(search);
    await user.type(search, 'mer_db');
    expect(names()).toEqual(['MER']);
    await user.clear(search);
    await user.type(search, 'general info');
    expect(names()).toEqual(['System state', 'Uptime']);
    await user.clear(search);
    await user.type(search, 'zzz');
    expect(screen.getByText('No metric matches. Try a shorter word.')).toBeInTheDocument();
  });

  it('is accessible in both themes', async () => {
    const { container } = renderWidget(table(), transport({ data: DATA, snapshot: SNAPSHOT }));
    await open();
    await screen.findAllByRole('row');
    await expectAccessibleInBothThemesOf(container);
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
    const pin = await screen.findByRole('button', { name: 'Add MER to the dashboard' });
    expect(pin).toHaveAttribute('aria-pressed', 'false');
    await user.click(pin);
    await waitFor(() => {
      expect(server.puts).toHaveLength(1);
    });
    const saved = JSON.stringify(server.puts[0]);
    expect(saved).toContain('"type":"number-card"');
    expect(saved).toContain('"series":"pipeline.mer_db"');
    expect(await screen.findByRole('button', { name: 'Remove MER from the dashboard' })).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Remove MER from the dashboard' }));
    await waitFor(() => {
      expect(server.puts).toHaveLength(2);
    });
    expect(JSON.stringify(server.puts[1])).not.toContain('"type":"number-card"');
  });
});
