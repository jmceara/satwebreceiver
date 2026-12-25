// SPDX-License-Identifier: GPL-3.0-or-later

import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryRouter, Navigate, RouterProvider } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../api/errors';
import type { ConfigDocument, PipelineSummary, SdrDevice } from '../api/types';
import { PermissionsProvider } from '../app/permissions';
import en from '../i18n/locales/en.json';
import pt from '../i18n/locales/pt-BR.json';
import { INTERFACE_MODE_KEY, useInterfaceMode } from '../shared/interfaceMode';
import { accessibilityViolations } from '../test/axe';
import { TestProviders } from '../test/providers';
import { AIRSPY_CAPABILITIES, AIRSPY_DEVICE, AIRSPY_ID, DRIVERS, GOES_19, GOES_PLUGIN, RTL_CAPABILITIES, RTL_DEVICE, RTL_ID, satellite } from '../test/simpleSetupFixtures';
import { AntennaPage } from './antenna/AntennaPage';
import { FirstRunPage } from './first-run/FirstRunPage';
import { ImagesPage } from './images/ImagesPage';
import { SettingsPage } from './settings/SettingsPage';
import { SimpleApp } from './SimpleApp';
import type { SimpleServices } from './useStation';
import { useSimpleRedirect } from './useSimpleRedirect';

const NOW = '2026-12-24T12:00:00.000Z';
const WEST = satellite('goes-18', 'GOES-18', 'transmitting');

const RECEPTION = {
  name: 'goes-19-rtlsdr',
  plugin: 'goes-hrit',
  pipeline: 'goes-hrit-reception',
  source: RTL_ID,
  satellite: 'goes-19',
  autostart: true,
  state: { name: 'Running', reason: null, since: NOW },
  lastError: null,
  restartNeeded: false,
} as PipelineSummary;

interface Options {
  readonly devices?: readonly SdrDevice[];
  readonly receptions?: readonly PipelineSummary[];
  readonly place?: { readonly latitude: number; readonly longitude: number } | null;
  readonly saveError?: Error;
  readonly path?: string;
}

/** A station that keeps what is saved, as the real one does. */
function station({ devices = [RTL_DEVICE], receptions = [RECEPTION], place = { latitude: 19.43, longitude: -99.13 }, saveError }: Options) {
  let revision = 1;
  const settings: Record<string, Record<string, unknown>> = {
    antenna: { station: { name: 'Roof', ...place } },
    sdr: { devices: receptions.length === 0 ? {} : { [RTL_ID]: { connectAtStartup: true, biasTee: false } }, maxConnectedDevices: 2 },
    pipelines: {
      instances: Object.fromEntries(
        receptions.map((item) => [item.name, { plugin: item.plugin, pipeline: item.pipeline, source: { device: item.source }, satellite: item.satellite, autostart: item.autostart }]),
      ),
    },
    satellites: { selection: {} },
  };
  const policy = (rule: string) => ({
    id: `composite-${rule}`,
    name: rule,
    enabled: true,
    maxAge: { value: 2, unit: 'days' },
    satellites: [],
    productTypes: [],
    statuses: [],
  });
  const policies = [policy('usrg-geocolor'), policy('usrg-geocolor-himawari9')];
  const list = () =>
    receptions.map((item) => {
      const stored = (settings['pipelines']?.['instances'] as Record<string, { satellite: string; source: { device: string } }>)[item.name];
      return { ...item, satellite: stored?.satellite ?? item.satellite, source: stored?.source.device ?? item.source };
    });
  const save = vi.fn((section: string, values: Record<string, unknown>) => {
    if (saveError !== undefined) return Promise.reject(saveError);
    settings[section] = values;
    revision += 1;
    return Promise.resolve({ revision: `r${String(revision)}`, changedSections: [section], restartPending: [], warnings: [] });
  });
  const command = vi.fn(() => Promise.resolve(RECEPTION));
  const select = vi.fn((pipeline: string, profile: string) => {
    settings['satellites'] = { selection: { [pipeline]: profile } };
    return Promise.resolve({});
  });
  const elevations: Record<string, number> = { 'goes-19': 55, 'goes-18': 42 };
  const capabilities: Record<string, unknown> = { [RTL_ID]: RTL_CAPABILITIES, [AIRSPY_ID]: AIRSPY_CAPABILITIES };
  const api = {
    getConfig: () => Promise.resolve({ revision: `r${String(revision)}`, restartPending: [], settings: structuredClone(settings) } as unknown as ConfigDocument),
    saveConfigSection: save,
    getSatellites: () => Promise.resolve({ revision: 's', profiles: [GOES_19, WEST], skipped: [], ignoredOverrides: [], selections: [], suggestion: null }),
    getPlugins: () => Promise.resolve({ contract: '1.0', plugins: [{ position: 0, id: 'goes-hrit', state: 'available', reasons: [] }] }),
    getPlugin: () => Promise.resolve({ position: 0, id: 'goes-hrit', state: 'available', reasons: [], metadata: GOES_PLUGIN }),
    // The station decides from the place it has registered.
    getSatelliteOffer: () => {
      const located = typeof (settings['antenna']?.['station'] as { latitude?: number }).latitude === 'number';
      return Promise.resolve({
        located,
        lowestElevationDeg: 5,
        best: located ? 'goes-19' : null,
        satellites: ['goes-19', 'goes-18'].map((id) => ({
          id,
          name: id,
          elevationDeg: located ? (elevations[id] ?? null) : null,
          receivable: true,
          reason: null,
          needsClearHorizon: false,
        })),
      });
    },
    getSdrDevices: () => Promise.resolve({ revision: 1, lastScan: NOW, scanIntervalSeconds: 3, devices, drivers: DRIVERS }),
    rescanSdrDevices: vi.fn(() => Promise.resolve({ revision: 2, lastScan: NOW, scanIntervalSeconds: 3, devices, drivers: DRIVERS })),
    getSdrCapabilities: (id: string) => Promise.resolve({ device: id, source: 'probed', observedAt: NOW, capabilities: capabilities[id] ?? null }),
    probeSdrDevice: (id: string) => Promise.resolve({ device: id, source: 'probed', observedAt: NOW, capabilities: capabilities[id] ?? null }),
    changeSdrSettings: vi.fn(() => Promise.resolve({})),
    getPipelines: () => Promise.resolve({ instances: list() }),
    commandPipeline: command,
    selectSatellite: select,
    getAlignmentSignal: () => {
      const metric = (value: number | null) => ({ value, provenance: null, sampledAt: NOW });
      return Promise.resolve({
        time: NOW,
        minIntervalMs: 250,
        spectrum: { state: 'noDevice' },
        decoder: { state: 'available', channelErrorRatePercent: metric(1), signalLevelDbfs: metric(null), framesSynchronized: metric(null), syncLosses: metric(null) },
      });
    },
    getPointing: () => Promise.reject(new ApiClientError({ kind: 'network', code: 'network', status: null, message: '' } as never)),
    getMonitorSnapshot: () => Promise.resolve({ measurements: [{ name: 'storage.volume0_used_percent', value: 31, thresholds: { warning: 85, error: 95 } }] }),
    getProducts: () => Promise.resolve({ items: [], total: 0, offset: 0, limit: 12, nextCursor: null }),
  };
  const retention = {
    getRetention: () => Promise.resolve({ policies: structuredClone(policies) }),
    saveRetentionPolicy: vi.fn((id: string, values: { limit: number }) => {
      const stored = policies.find((candidate) => candidate.id === id);
      if (stored !== undefined) stored.maxAge.value = values.limit;
      return Promise.resolve({});
    }),
    previewRetentionPolicy: () => Promise.resolve({ digest: 'd' }),
    enableRetentionPolicy: vi.fn(() => Promise.resolve({})),
  };
  const services = { api, socket: { subscribe: () => () => undefined }, retention } as unknown as SimpleServices;
  return { services, settings, save, command, select, api, retention };
}

/** Without the styles both bars of the screens are there, the one of a phone and the one of a wide screen; a browser shows one of them. */
const violations = async () => (await accessibilityViolations(document.body)).filter(({ id }) => id !== 'landmark-unique');

/** Stands for the full interface: its gate, a screen and the switch of the mode. */
function FullInterface() {
  const target = useSimpleRedirect();
  const { mode, setMode } = useInterfaceMode();
  if (target !== null) return <Navigate to={target} replace />;
  return (
    <button
      type="button"
      onClick={() => {
        setMode(mode === 'simple' ? 'advanced' : 'simple');
      }}
    >
      full interface
    </button>
  );
}

async function open(options: Options = {}, { language = 'en', granted }: { language?: 'en' | 'pt-BR'; granted?: readonly string[] } = {}) {
  const fake = station(options);
  const router = createMemoryRouter(
    [
      {
        path: 'simple',
        element: <SimpleApp services={fake.services} />,
        children: [
          { index: true, element: <ImagesPage /> },
          { path: 'antenna', element: <AntennaPage /> },
          { path: 'antenna/align', element: null },
          { path: 'setup', element: <FirstRunPage /> },
          { path: 'settings', element: <SettingsPage /> },
        ],
      },
      { path: '*', element: <FullInterface /> },
    ],
    { initialEntries: [options.path ?? '/simple/settings'] },
  );
  const app = <RouterProvider router={router} />;
  const { container } = render(
    <TestProviders language={language}>{granted === undefined ? app : <PermissionsProvider granted={new Set(granted)}>{app}</PermissionsProvider>}</TestProviders>,
  );
  if ((options.path ?? '/simple/settings') === '/simple/settings') await screen.findByRole('heading', { level: 1 });
  return { ...fake, router, container };
}

const row = (name: RegExp) => screen.findByRole('button', { name });
const inSheet = () => within(screen.getByRole('dialog'));
const openSheet = async (name: RegExp) => {
  const button = await row(name);
  button.focus();
  fireEvent.click(button);
  return button;
};

beforeEach(() => {
  window.localStorage.clear();
  window.sessionStorage.clear();
});

describe('the frame of the Simple mode', () => {
  it('has the three screens and the signal', async () => {
    const { router } = await open();
    expect(await screen.findByRole('link', { name: 'Good signal' })).toHaveAttribute('href', '/simple/antenna');
    const tabs = screen.getAllByRole('navigation', { name: 'Main' })[0];
    if (tabs === undefined) throw new Error('no tabs');
    expect(within(tabs).getAllByRole('link').map((link) => link.textContent)).toEqual(['Images', 'Antenna', 'Settings']);
    expect(within(tabs).getByRole('link', { name: 'Settings' })).toHaveAttribute('aria-current', 'page');

    fireEvent.click(within(tabs).getByRole('link', { name: 'Antenna' }));
    expect(router.state.location.pathname).toBe('/simple/antenna');
    // The new screen starts at its title.
    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 1, name: 'Good signal' })).toHaveFocus();
    });
    expect(screen.queryByRole('link', { name: 'Good signal' })).toBeNull();
    fireEvent.click(within(tabs).getByRole('link', { name: 'Images' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Your first picture is on its way' })).toBeInTheDocument();
    expect(document.title).toBe('Images · SatWebReceiver');
  });

  it('goes to the Advanced mode and back to the screens where each was left', async () => {
    const { router } = await open({ path: '/logs?level=error' });
    await act(() => router.navigate('/simple/settings'));
    fireEvent.click(await screen.findByRole('switch', { name: /Advanced mode/ }));
    expect(router.state.location.pathname).toBe('/simple/settings');
    fireEvent.click(inSheet().getByRole('button', { name: 'Turn on Advanced mode' }));
    await waitFor(() => {
      expect(`${router.state.location.pathname}${router.state.location.search}`).toBe('/logs?level=error');
    });
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('advanced');

    fireEvent.click(screen.getByRole('button', { name: 'full interface' }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple/settings');
    });
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('simple');
  });

  it('is what a new viewer sees, and an address of the full interface still opens its screen', async () => {
    const { router } = await open({ path: '/' });
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple');
    });
    await act(() => router.navigate('/logs'));
    expect(screen.getByRole('button', { name: 'full interface' })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe('/logs');
  });

  it('never opens its screens in the Advanced mode', async () => {
    window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
    const { router } = await open({ path: '/simple' });
    expect(await screen.findByRole('button', { name: 'full interface' })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe('/');
  });
});

describe('the Settings of the Simple mode', () => {
  it('shows the station in plain words', async () => {
    await open();
    expect(await row(/^Location/)).toHaveTextContent('Mexico City, Mexico');
    await waitFor(async () => {
      expect(await row(/^Satellite/)).toHaveTextContent('GOES-19, the best for your location');
    });
    expect(await row(/^Receiver/)).toHaveTextContent('RTL-SDR Blog V3, working');
    expect(await row(/^Keep pictures for/)).toHaveTextContent('2 days');
    expect(await screen.findByText('Plenty of space')).toBeInTheDocument();
  });

  it('saves the location and reads it back, keeping the other facts of the station', async () => {
    const { settings } = await open();
    await openSheet(/^Location/);
    fireEvent.change(inSheet().getByLabelText('Or type your city'), { target: { value: 'sao paulo' } });
    fireEvent.click(inSheet().getByRole('button', { name: 'São Paulo, Brazil' }));
    fireEvent.click(inSheet().getByRole('button', { name: 'Use this place' }));
    await waitFor(async () => {
      expect(await row(/^Location/)).toHaveTextContent('São Paulo, Brazil');
    });
    expect(settings['antenna']).toEqual({ station: { name: 'Roof', latitude: -23.55, longitude: -46.63 } });
    expect(screen.getByText('Saved')).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('takes the location of the device, and says what to do when the browser refuses it', async () => {
    let answer: 'refuse' | 'give' = 'refuse';
    Object.defineProperty(navigator, 'geolocation', {
      configurable: true,
      value: {
        getCurrentPosition: (give: (position: unknown) => void, refuse: () => void) => {
          if (answer === 'refuse') refuse();
          else give({ coords: { latitude: 10.5, longitude: 20.25, altitude: null } });
        },
      },
    });
    try {
      await open();
      await openSheet(/^Location/);
      fireEvent.click(inSheet().getByRole('button', { name: 'Use the location of this device' }));
      expect(inSheet().getByRole('alert')).toHaveTextContent('The browser did not say where you are');
      answer = 'give';
      fireEvent.click(inSheet().getByRole('button', { name: 'Use the location of this device' }));
      expect(inSheet().queryByRole('alert')).toBeNull();
      expect(inSheet().getByText('10.50° N, 20.25° E')).toBeInTheDocument();
    } finally {
      Reflect.deleteProperty(navigator, 'geolocation');
    }
  });

  it('changes the satellite, starts the reception again and leads to the antenna', async () => {
    const { settings, command, router } = await open();
    await waitFor(async () => {
      expect(await row(/^Satellite/)).toHaveTextContent('GOES-19');
    });
    await openSheet(/^Satellite/);
    expect(inSheet().getByRole('radio', { name: /Best for your location/ })).toBeChecked();
    expect(inSheet().getByRole('button', { name: 'Keep this satellite' })).toBeEnabled();
    fireEvent.click(inSheet().getByRole('radio', { name: /^GOES-18/ }));
    expect(inSheet().getByText('The antenna must be pointed again')).toBeInTheDocument();
    fireEvent.click(inSheet().getByRole('button', { name: 'Change and point the antenna' }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple/antenna/align');
    });
    expect(settings['pipelines']).toMatchObject({ instances: { 'goes-19-rtlsdr': { satellite: 'goes-18', source: { device: RTL_ID }, autostart: true } } });
    expect(command).toHaveBeenCalledWith('goes-19-rtlsdr', 'restart');
  });

  it('changes the receiver with the settings the new one needs, and reads it back', async () => {
    const { settings, command } = await open({ devices: [RTL_DEVICE, AIRSPY_DEVICE] });
    await waitFor(async () => {
      expect(await row(/^Satellite/)).toHaveTextContent('GOES-19');
    });
    await openSheet(/^Receiver/);
    expect(inSheet().getByText('We found two. Which one is connected to the antenna?')).toBeInTheDocument();
    fireEvent.click(inSheet().getByRole('radio', { name: /Airspy Mini/ }));
    fireEvent.click(inSheet().getByRole('button', { name: 'Use this receiver' }));
    await waitFor(async () => {
      expect(await row(/^Receiver/)).toHaveTextContent('Airspy Mini, working');
    });
    expect(settings['sdr']).toMatchObject({ maxConnectedDevices: 2, devices: { [AIRSPY_ID]: { settings: { frequencyHz: 1_694_100_000 } } } });
    expect(command).toHaveBeenCalledWith('goes-19-rtlsdr', 'restart');
  });

  it('creates the reception of a new station when its satellite is chosen', async () => {
    const { settings, router } = await open({ receptions: [] });
    await waitFor(async () => {
      expect(await row(/^Satellite/)).toHaveTextContent('Not chosen');
    });
    expect(await row(/^Receiver/)).toHaveTextContent('Not chosen');
    await openSheet(/^Satellite/);
    fireEvent.click(inSheet().getByRole('button', { name: 'Use this satellite' }));
    await waitFor(() => {
      expect(settings['pipelines']).toMatchObject({ instances: { 'goes-19-rtlsdr': { satellite: 'goes-19', source: { device: RTL_ID }, autostart: true } } });
    });
    // The first choice of a satellite stays in Settings.
    expect(router.state.location.pathname).toBe('/simple/settings');
  });

  it('remembers the satellite while there is no receiver, and says how to connect one', async () => {
    const { select } = await open({ receptions: [], devices: [] });
    await waitFor(async () => {
      expect(await row(/^Satellite/)).toHaveTextContent('Not chosen');
    });
    await openSheet(/^Satellite/);
    fireEvent.click(inSheet().getByRole('button', { name: 'Use this satellite' }));
    await waitFor(async () => {
      expect(await row(/^Satellite/)).toHaveTextContent('GOES-19');
    });
    expect(select).toHaveBeenCalledWith('default', 'goes-19', 'r1');
    await openSheet(/^Receiver/);
    expect(inSheet().getByText('No receiver found')).toBeInTheDocument();
    expect(inSheet().getByRole('button', { name: 'Use this receiver' })).toBeDisabled();
    expect(inSheet().getByRole('button', { name: 'Search again' })).toBeEnabled();
  });

  it('asks before the power through the cable goes on, and not before it goes off', async () => {
    const { settings } = await open();
    const bias = () => screen.getByRole('switch', { name: /Bias-T/ });
    await waitFor(() => {
      expect(bias()).toBeEnabled();
    });
    fireEvent.click(bias());
    fireEvent.click(inSheet().getByRole('button', { name: 'Leave it off' }));
    expect(bias()).not.toBeChecked();
    fireEvent.click(bias());
    fireEvent.click(inSheet().getByRole('button', { name: 'I have the amplifier, turn on' }));
    await waitFor(() => {
      expect(bias()).toBeChecked();
    });
    expect(settings['sdr']).toMatchObject({ devices: { [RTL_ID]: { biasTee: true } } });
    await waitFor(() => {
      expect(bias()).toBeEnabled();
    });
    fireEvent.click(bias());
    expect(screen.queryByRole('dialog')).toBeNull();
    await waitFor(() => {
      expect(bias()).not.toBeChecked();
    });
  });

  it('keeps the pictures for the time chosen', async () => {
    await open();
    await openSheet(/^Keep pictures for/);
    expect(inSheet().getByRole('radio', { name: /2 days/ })).toBeChecked();
    fireEvent.click(inSheet().getByRole('radio', { name: /1 month/ }));
    fireEvent.click(inSheet().getByRole('button', { name: 'Save' }));
    await waitFor(async () => {
      expect(await row(/^Keep pictures for/)).toHaveTextContent('1 month');
    });
  });

  it('changes the language and the theme at once', async () => {
    await open();
    fireEvent.click(screen.getByRole('button', { name: 'Dark' }));
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(screen.getByRole('button', { name: 'Dark' })).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Light' }));
    expect(document.documentElement.dataset.theme).toBe('light');
    fireEvent.click(screen.getByRole('button', { name: 'Português' }));
    expect(screen.getByRole('heading', { level: 1, name: 'Ajustes' })).toBeInTheDocument();
  });

  it('says why a change was not saved and keeps the question open', async () => {
    const conflict = new ApiClientError({ kind: 'api', status: 409, errorClass: 'conflict', code: 'config.revision_conflict', message: 'x' });
    await open({ saveError: conflict });
    await openSheet(/^Location/);
    fireEvent.change(inSheet().getByLabelText('Or type your city'), { target: { value: 'recife' } });
    fireEvent.click(inSheet().getByRole('button', { name: 'Recife, Brazil' }));
    fireEvent.click(inSheet().getByRole('button', { name: 'Use this place' }));
    expect(await inSheet().findByRole('alert')).toHaveTextContent('Something was changed on another screen meanwhile');
  });

  it('shows the station and changes nothing without the permission', async () => {
    await open({}, { granted: ['config.view', 'sdr.view', 'pipelines.view', 'satellites.view', 'antenna.view', 'images.view', 'monitor.view'] });
    expect(await screen.findByText('Mexico City, Mexico')).toBeInTheDocument();
    expect(screen.queryByText('Change')).toBeNull();
    expect(screen.getByRole('switch', { name: /Bias-T/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Dark' })).toBeEnabled();
  });

  it('leaves a station with several receptions to the Advanced mode', async () => {
    await open({ receptions: [RECEPTION, { ...RECEPTION, name: 'second' }] });
    expect(await screen.findByText('This station has more than one reception')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Satellite/ })).toBeNull();
    expect(await row(/^Location/)).toBeEnabled();
  });
});

describe('the types of picture', () => {
  it('shows three types on a new station and keeps at least one on', async () => {
    const { settings, retention, container } = await open();
    await openSheet(/^Types of picture/);
    const on = () => inSheet().getAllByRole('switch', { checked: true });
    expect(inSheet().getAllByRole('switch')).toHaveLength(7);
    expect(on()).toHaveLength(3);
    expect(inSheet().getByText(/about 4.8 GB for 2 days/)).toBeInTheDocument();
    expect(await violations()).toEqual([]);
    fireEvent.click(inSheet().getByRole('switch', { name: /^Clouds/ }));
    fireEvent.click(inSheet().getByRole('switch', { name: /^Moisture/ }));
    expect(inSheet().getByRole('switch', { name: /^The Earth in colour/ })).toBeDisabled();
    fireEvent.click(inSheet().getByRole('switch', { name: /^Storms/ }));
    fireEvent.click(inSheet().getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(settings['images']).toMatchObject({ simpleTypeColour: true, simpleTypeClouds: false, simpleTypeMoisture: false, simpleTypeStorms: true });
    expect(retention.saveRetentionPolicy).toHaveBeenCalled();
    expect(container).toBeInTheDocument();
  });
});

describe('the watermark', () => {
  it('signs the pictures with a name and keeps what was chosen', async () => {
    const { settings } = await open();
    await openSheet(/^Watermark/);
    fireEvent.click(inSheet().getByRole('switch', { name: /Sign my pictures/ }));
    fireEvent.change(inSheet().getByLabelText('Your name or the name of the station'), { target: { value: 'Roof' } });
    fireEvent.click(inSheet().getByRole('button', { name: 'Top left' }));
    expect(await violations()).toEqual([]);
    fireEvent.click(inSheet().getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(settings['images']).toMatchObject({ watermark: { scope: 'all', text: { content: 'Roof\n{time}' }, placement: { anchor: 'topLeft' } } });
  });
});

describe('the keyboard and the screen reader', () => {
  it('keeps the focus inside the question and returns it to what opened it', async () => {
    const { container } = await open();
    const opener = await openSheet(/^Keep pictures for/);
    const dialog = screen.getByRole('dialog', { name: 'Keep pictures for' });
    expect(within(dialog).getByRole('heading')).toHaveFocus();
    expect(container.querySelector('.sm-base')).toHaveAttribute('inert');
    const save = within(dialog).getByRole('button', { name: 'Save' });
    save.focus();
    fireEvent.keyDown(save, { key: 'Tab' });
    expect(within(dialog).getByRole('button', { name: 'Close' })).toHaveFocus();
    fireEvent.keyDown(document.activeElement ?? dialog, { key: 'Tab', shiftKey: true });
    expect(save).toHaveFocus();
    fireEvent.keyDown(save, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    await waitFor(() => {
      expect(opener).toHaveFocus();
    });
  });

  it('has no accessibility violation, on the page and in each question', async () => {
    await open({ devices: [RTL_DEVICE, AIRSPY_DEVICE] });
    await waitFor(async () => {
      expect(await row(/^Satellite/)).toHaveTextContent('GOES-19');
    });
    expect(await violations()).toEqual([]);
    for (const name of [/^Location/, /^Satellite/, /^Receiver/, /^Keep pictures for/]) {
      await openSheet(name);
      expect(await violations(), String(name)).toEqual([]);
      fireEvent.click(inSheet().getByRole('button', { name: 'Close' }));
    }
  });
});

describe('the words of the Simple mode', () => {
  const texts = (value: unknown): string[] =>
    typeof value === 'string' ? [value] : typeof value === 'object' && value !== null ? Object.values(value).flatMap(texts) : [];

  it('has none of the technical words that ADR-046 leaves out', () => {
    const left = /\b(dB|dBm|SNR|MER|BER|HRIT|LRIT|VCDU|plugins?|pipelines?|sample rate|taxa de amostragem|frequency|frequência|gain|ganho|canal|canais|channels?|GeoColor|MHz|MS\/s|azimuth|azimute|elevation|elevação|skew)\b/i;
    for (const catalog of [en, pt]) expect(texts(catalog.simpleApp).filter((text) => left.test(text))).toEqual([]);
  });
});

describe('the first run', () => {
  const next = () => screen.getByRole('button', { name: 'Continue' });

  it('asks the place, the satellite and the receiver, keeps each answer and creates the reception', async () => {
    const { router, settings } = await open({ receptions: [], place: null, path: '/simple' });
    expect(await screen.findByRole('heading', { level: 1, name: 'Where are you?' })).toHaveFocus();
    expect(router.state.location.pathname).toBe('/simple/setup');
    expect(screen.getByText('Step 1 of 5')).toBeInTheDocument();
    expect(next()).toBeDisabled();
    expect(await violations()).toEqual([]);

    fireEvent.change(screen.getByLabelText('Or type your city'), { target: { value: 'nowhere' } });
    expect(screen.getByText('We do not know this city. Tap the map, near it.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Or type your city'), { target: { value: 'recife' } });
    fireEvent.click(screen.getByRole('button', { name: 'Recife, Brazil' }));
    expect(screen.queryByRole('button', { name: 'Skip' })).toBeNull();
    fireEvent.click(next());

    expect(await screen.findByRole('radio', { name: /Best for your location/ })).toBeChecked();
    expect(screen.getByRole('heading', { level: 1, name: 'Which satellite?' })).toHaveFocus();
    expect(settings['antenna']).toEqual({ station: { name: 'Roof', latitude: -8.05, longitude: -34.9 } });
    fireEvent.click(next());

    expect(await screen.findByText('Found and ready')).toBeInTheDocument();
    expect(settings['satellites']).toEqual({ selection: { default: 'goes-19' } });
    const bias = screen.getByRole('switch', { name: /Bias-T/ });
    await waitFor(() => {
      expect(bias).toBeEnabled();
    });
    expect(bias).not.toBeChecked();
    fireEvent.click(bias);
    fireEvent.click(screen.getByRole('button', { name: 'I have the amplifier, turn on' }));
    expect(bias).toBeChecked();
    fireEvent.click(next());
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple/antenna/align');
    });
    const [reception] = Object.values(settings['pipelines']?.['instances'] as Record<string, unknown>);
    expect(reception).toMatchObject({ satellite: 'goes-19', source: { device: RTL_ID } });
    expect(settings['sdr']).toMatchObject({ devices: { [RTL_ID]: { biasTee: true } } });
  });

  it('marks the place on the map with the keyboard', async () => {
    await open({ receptions: [], place: null, path: '/simple/setup' });
    fireEvent.keyDown(await screen.findByRole('application'), { key: 'ArrowRight' });
    expect(screen.getByText(/^Point marked on the map/)).toBeInTheDocument();
    expect(next()).toBeEnabled();
  });

  it('continues where it stopped, goes back, and claims no best satellite when the place was skipped', async () => {
    const first = await open({ receptions: [], place: null, path: '/simple/setup' });
    fireEvent.click(await screen.findByRole('button', { name: 'Skip' }));
    expect(await screen.findByText('We do not know where you are yet')).toBeInTheDocument();
    expect(screen.queryByText('Best for your location')).toBeNull();
    expect(next()).toBeDisabled();
    fireEvent.click(screen.getByRole('radio', { name: /^GOES-18/ }));
    fireEvent.click(next());
    expect(await screen.findByRole('heading', { level: 1, name: 'Your receiver' })).toBeInTheDocument();
    expect(first.settings['satellites']).toEqual({ selection: { default: 'goes-18' } });
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(await screen.findByRole('radio', { name: /^GOES-18/ })).toBeChecked();
    cleanup();

    // Another browser: the place is known, the satellite is not.
    await open({ receptions: [], path: '/simple' });
    expect(await screen.findByRole('heading', { level: 1, name: 'Which satellite?' })).toBeInTheDocument();
  });

  it('stays on the receiver without one, and says so', async () => {
    await open({ receptions: [], devices: [], place: { latitude: 0, longitude: -60 }, path: '/simple/setup' });
    await screen.findByRole('radio', { name: /Best/ });
    fireEvent.click(next());
    expect(await screen.findByText('No receiver found')).toBeInTheDocument();
    expect(next()).toBeDisabled();
  });

  it('says why an answer was not saved and stays on the question', async () => {
    await open({ receptions: [], saveError: new Error('offline'), place: null, path: '/simple/setup' });
    fireEvent.keyDown(await screen.findByRole('application'), { key: 'ArrowUp' });
    fireEvent.click(next());
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Where are you?' })).toBeInTheDocument();
  });

  it('asks nothing of a station that receives, nor of a person who cannot change it', async () => {
    const { router } = await open({ path: '/simple/setup' });
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple');
    });
    cleanup();
    const viewer = await open({ receptions: [], path: '/simple' }, { granted: ['config.view'] });
    await screen.findAllByRole('link', { name: 'No signal' });
    expect(viewer.router.state.location.pathname).toBe('/simple');
  });
});
