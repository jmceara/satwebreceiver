// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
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
import type { ChainStageData, InstanceChain } from './data/chain';
import { DASHBOARD_STYLES_DATA } from './styles';
import { measurement, snapshot, transport } from './widgets/historyTesting';

vi.mock('uplot', async () => (await import('./widgets/historyTesting')).fakeUplot([]));

const found = DASHBOARD_STYLES_DATA['signal-chain'];
if (found === undefined) throw new Error('Style C is missing');
const CHAIN = found;

const pageOf = (preset: DashboardPreset): PageLayout => {
  const page = CHAIN.presets[preset]['main'];
  if (page === undefined) throw new Error(`No page in ${preset}`);
  return page;
};
const sizeOfPage = (page: PageLayout) => {
  const types = new Map(page.widgets.map((widget) => [widget.id, widget.type]));
  return (id: string, target: DeviceClass) => (WIDGET_REGISTRY.get(types.get(id) ?? '')?.sizes ?? UNKNOWN_SIZE)[target];
};

describe('the definition of style C (signal-chain)', () => {
  it('has one page whose range every chart follows', () => {
    expect(CHAIN.pages.map((entry) => entry.id)).toEqual(['main']);
    expect(CHAIN.chrome).toEqual({ chain: true, range: true });
    expect(CHAIN.defaultDensity).toBe('comfortable');
  });

  it('has the widgets of the approved mockup, in its order', () => {
    expect(pageOf('owner').widgets.map((widget) => widget.id)).toEqual(['chain', 'figures', 'spectrum', 'constellation', 'history', 'gauges', 'losses', 'health', 'images', 'metrics']);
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

});

// ---- the page ----

const RUNNING = { name: 'goes-hrit', plugin: 'goes', pipeline: 'goes-hrit', source: 'x', satellite: 'goes-19', autostart: true, state: { name: 'Running', reason: null, since: '2026-12-24T04:00:00Z', cause: null }, lastError: null } as const;
const start = Date.parse('2026-12-24T10:20:00Z') / 1000;
const HISTORY = {
  'pipeline.snr_db': { start, values: [5, 5, 6], mean: 5.3 },
  'pipeline.mer_db': { start, values: [5, 5, 5], mean: 5 },
  'pipeline.packets_received': { start, values: [0, 400, 800], change: 800 },
  'pipeline.packets_lost': { start, values: [0, 100, 200], change: 200 },
  'cpu.usage_percent': { start, values: [10, 11, 12], mean: 11 },
};
const LIVE = snapshot([
  measurement('pipeline.running', 1),
  measurement('pipeline.locked', 1),
  measurement('pipeline.packets_received', 800),
  measurement('pipeline.packets_lost', 200),
  measurement('pipeline.vcdus_skipped', 90),
  measurement('pipeline.products_stored', 7),
  measurement('pipeline.storage_failures', 0),
  measurement('pipeline.products_skipped.text', 21),
]);
const stage = (id: string, over: Partial<ChainStageData> = {}): ChainStageData => ({ stage: id, state: 'counting', unit: 'frames', in: 1000, out: 1000, lost: null, dropped: null, events: [], ...over });
const GOES: InstanceChain = {
  instance: 'goes-hrit',
  pipeline: 'goes-hrit',
  run: 1,
  running: true,
  stages: [
    stage('receiver', { unit: 'samples' }),
    stage('demodulator', { unit: 'samples' }),
    stage('frame-sync'),
    stage('error-correction', { out: 990, lost: [{ reason: 'uncorrectable', count: 10 }] }),
    stage('packets', { unit: 'packets', in: 1000, out: 800, lost: [{ reason: 'sequence_gap', count: 200 }] }),
    stage('files', { unit: 'files', in: 40, out: 40 }),
    stage('images', { unit: 'images', in: 9, out: 9 }),
    stage('storage', { state: 'notImplemented', unit: 'products', in: null, out: null }),
  ],
};

interface Subscriber {
  readonly onEvent: (event: { readonly data: unknown }) => void;
  readonly onStale?: () => void;
}
/** The socket of the page: who follows each channel, and a way to send it a message. */
function sockets() {
  const followers = new Map<string, Set<Subscriber>>();
  const subscribe = (channel: string, _accept: unknown, subscriber: Subscriber) => {
    const all = followers.get(channel) ?? new Set();
    followers.set(channel, all.add(subscriber));
    return () => {
      all.delete(subscriber);
    };
  };
  return {
    socket: { subscribe, subscribeSpectrum: () => () => undefined },
    following: (channel: string) => followers.get(channel)?.size ?? 0,
    send: (channel: string, data: unknown) => {
      act(() => {
        for (const subscriber of followers.get(channel) ?? []) subscriber.onEvent({ data });
      });
    },
    stale: (channel: string) => {
      act(() => {
        for (const subscriber of followers.get(channel) ?? []) subscriber.onStale?.();
      });
    },
  };
}

const DEFAULTS: UiPreferencesAnswer['defaults'] = { dashboardStyle: 'signal-chain', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };
const client: UiPreferencesClient = {
  getUiPreferences: () => Promise.resolve({ revision: 0, updatedAt: null, preferences: null, defaults: DEFAULTS }),
  saveUiPreferences: () => Promise.resolve({ revision: 1, updatedAt: 'now' }),
};

async function openPage(options: { chain?: readonly InstanceChain[]; language?: 'en' | 'pt-BR'; idle?: boolean } = {}) {
  const service = new PreferencesService({ client });
  await service.attach('ana');
  const mocked = transport({
    ...(options.idle === true ? {} : { data: HISTORY, snapshot: LIVE }),
    content: {
      getProducts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 1, nextCursor: null })),
      getAlerts: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 6, now: 'x' })),
      getReceptions: vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 30, now: 'x' })),
    },
  });
  const wire = sockets();
  const pipelines = { api: { getPipelines: () => Promise.resolve({ instances: options.idle === true ? [] : [RUNNING] }) }, socket: { subscribe: () => () => undefined } };
  render(
    <TestProviders language={options.language}>
      <MemoryRouter>
        <PermissionsProvider granted={new Set<string>(PERMISSIONS)}>
          <PreferencesContext.Provider value={service}>
            <DashboardPage
              services={{ api: { getSystemInfo: () => Promise.resolve(sample as SystemInfo) }, socket: { subscribeSystemStatus: () => () => undefined } }}
              monitorServices={mocked.services.monitor}
              processingServices={{ pipelines, monitor: mocked.services.monitor }}
              contentServices={{ ...mocked.content, socket: wire.socket as unknown as typeof mocked.content.socket }}
              historyApi={mocked.services.api}
              recoveryServices={undefined}
            />
          </PreferencesContext.Provider>
        </PermissionsProvider>
      </MemoryRouter>
    </TestProviders>,
  );
  await screen.findByRole('button', { name: /Edit dashboard|Editar dashboard/ });
  await vi.waitFor(() => {
    expect(wire.following('pipelines.chain')).toBeGreaterThan(0);
  });
  wire.send('pipelines.chain', { instances: options.chain ?? [GOES] });
  return wire;
}
const box = (id: string) => document.querySelector<HTMLElement>(`[data-widget-id="${id}"]`) as HTMLElement;

beforeEach(() => {
  window.localStorage.clear();
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1440 });
  Element.prototype.scrollIntoView = vi.fn();
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('the Signal chain dashboard page', () => {
  it('says in a sentence what is received and the largest real loss', async () => {
    await openPage();
    expect(await screen.findByText('Receiving GOES-19.')).toBeInTheDocument();
    expect(screen.getByText(/20\.0 % of packets never arrived/)).toBeInTheDocument();
  });

  it('draws each stage with what left it, damage apart from what a setting leaves out', async () => {
    await openPage();
    const stages = await within(box('chain')).findAllByRole('button', { name: /SDR|Demodulator|Frame sync|Error correction|File reassembly|Image decoding|Storage/ });
    expect(stages).toHaveLength(7);
    expect(box('chain').querySelectorAll('.chain-exit[data-kind="lost"]')).toHaveLength(2);
    expect(within(box('chain')).getByText('packets lost')).toBeInTheDocument();
    expect(within(box('chain')).getByText('frames skipped by your settings')).toBeInTheDocument();
  });

  it('has no exit where every unit that entered passed on', async () => {
    await openPage({ chain: [{ ...GOES, stages: GOES.stages.map((entry) => ({ ...entry, out: entry.in, lost: entry.lost === null ? null : [] })) }] });
    await within(box('chain')).findByRole('button', { name: /File reassembly/ });
    expect(box('chain').querySelectorAll('.chain-exit[data-kind="lost"]')).toHaveLength(0);
    expect(screen.getByText('The link is locked and nothing was lost.', { exact: false })).toBeInTheDocument();
  });

  it('says Not Implemented for a stage the station does not count', async () => {
    const second = { ...GOES, instance: 'other' };
    await openPage({ chain: [GOES, second] });
    const storage = await within(box('chain')).findByRole('button', { name: /Storage/ });
    expect(within(storage).getByText('Not Implemented')).toBeInTheDocument();
  });

  it('opens the stage chosen in the ribbon or in the log of what left', async () => {
    await openPage();
    fireEvent.click(await within(box('chain')).findByRole('button', { name: /Error correction/ }));
    expect(within(box('chain')).getByRole('heading', { level: 3, name: 'Error correction' })).toBeInTheDocument();
    fireEvent.click(await within(box('losses')).findByRole('button', { name: /Packets lost/ }));
    expect(within(box('chain')).getByRole('heading', { level: 3, name: 'File reassembly' })).toBeInTheDocument();
  });

  it('filters the log by damage and by what a setting leaves out', async () => {
    await openPage();
    await within(box('losses')).findByRole('button', { name: /Packets lost/ });
    fireEvent.click(within(box('losses')).getByRole('button', { name: 'On purpose' }));
    expect(within(box('losses')).queryByRole('button', { name: /Packets lost/ })).toBeNull();
    expect(within(box('losses')).getByRole('button', { name: /Files not stored/ })).toBeInTheDocument();
  });

  it('shows the idle state and no figure while nothing is received', async () => {
    await openPage({ chain: [], idle: true });
    expect(await screen.findByText('No pipeline is set up.')).toBeInTheDocument();
    expect(await within(box('chain')).findByText('No reception to show')).toBeInTheDocument();
    expect(box('chain').querySelector('.chain')).toBeNull();
  });

  it('keeps the last figures and says so when the station stops answering', async () => {
    const wire = await openPage();
    await within(box('chain')).findByRole('button', { name: /File reassembly/ });
    wire.stale('pipelines.chain');
    expect(within(box('chain')).getByText('The station stopped answering. These are the last figures received.')).toBeInTheDocument();
  });

  it('follows the symbols only while the page is not paused, and says the eye diagram is not offered', async () => {
    const wire = await openPage();
    await vi.waitFor(() => {
      expect(wire.following('pipelines.constellation')).toBe(1);
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(wire.following('pipelines.constellation')).toBe(0);
    expect(wire.following('pipelines.chain')).toBe(0);
    fireEvent.click(screen.getByRole('button', { name: 'Resume' }));
    expect(wire.following('pipelines.constellation')).toBe(1);
    fireEvent.click(within(box('constellation')).getByRole('button', { name: 'Eye' }));
    expect(wire.following('pipelines.constellation')).toBe(0);
    expect(within(box('constellation')).getByText('Unsupported')).toBeInTheDocument();
  });

  it('does not follow the chain while the page is hidden', async () => {
    const wire = await openPage();
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    fireEvent(document, new Event('visibilitychange'));
    expect(wire.following('pipelines.chain')).toBe(0);
    visibility.mockReturnValue('visible');
    fireEvent(document, new Event('visibilitychange'));
    expect(wire.following('pipelines.chain')).toBeGreaterThan(0);
  });

  it('shows in the history the measurement a key figure asks for', async () => {
    await openPage();
    const choice = await within(box('history')).findByRole('combobox', { name: 'Measurement shown' });
    expect(choice).toHaveValue('signal');
    fireEvent.click(await within(box('figures')).findByRole('button', { name: /CPU/ }));
    expect(within(box('history')).getByRole('combobox', { name: 'Measurement shown' })).toHaveValue('host');
  });

  it('writes its own text in Brazilian Portuguese', async () => {
    await openPage({ language: 'pt-BR' });
    expect(await screen.findByText('Recebendo GOES-19.')).toBeInTheDocument();
    expect(await screen.findByRole('heading', { level: 2, name: 'O que saiu da cadeia, e por quê' })).toBeInTheDocument();
  });
});
