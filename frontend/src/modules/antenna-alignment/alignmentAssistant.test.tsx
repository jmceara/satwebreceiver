// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import listSample from '../../../../tests/data/api/satellites-list.json';
import { PermissionsProvider } from '../../app/permissions';
import { ApiClientError } from '../../api/errors';
import type {
  AlignmentAssistantSession,
  AlignmentEntry,
  AlignmentEntryRequest,
  ConfigDocument,
  OrbitalOverview,
  Pointing,
  SatelliteList,
  SdrDevice,
  SdrDeviceList,
  SdrDeviceStatus,
} from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import alignmentCss from '../../styles/components/alignment.css?raw';
import { signalOf } from '../../test/alignmentFixtures';
import { accessibilityViolations } from '../../test/axe';
import { POINTING, POINTING_ELEMENTS, pointingWith } from '../../test/pointingFixtures';
import { TestProviders } from '../../test/providers';
import { AlignmentAssistant, type AssistantApi, type AssistantTab } from './AlignmentAssistant';
import { AntennaAlignmentPage } from './AntennaAlignmentPage';
import { SUMMARY_PREFIX } from './assistantModel';

const LIST = listSample as SatelliteList;
const en = (key: string, params: Record<string, string | number> = {}) =>
  Object.entries(params).reduce((text, [k, v]) => text.replace(`{${k}}`, String(v)), CATALOGS.en.get(key) ?? key);
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;
const A = 'antennaAlignment.assistant.';

const STATION = { name: 'Home Observatory', latitude: -23.5505, longitude: -46.6333 };
const NOW = '2026-11-20T10:00:00Z';
const SAT = 'example-geo-1';

const config = (station: unknown = STATION): ConfigDocument => ({
  revision: 'r1',
  restartPending: [],
  settings: { antenna: { ...(station === null ? {} : { station }), antenna: { type: 'dish', diameterM: 1.2 }, pointing: { target: SAT } } },
});

const OVERVIEW: OrbitalOverview = {
  fetch: { enabled: false, available: true, refreshHours: 24, warnAfterDays: 7, sources: [], running: false, lastRefresh: null },
  satellites: [{ id: SAT, name: 'Example Geostationary 1', kind: 'builtin', orbit: 'geostationary', noradId: 41866, elements: null }],
  other: [],
};

const DEVICE: SdrDevice = {
  id: 'sim',
  driver: 'simulated',
  manufacturer: null,
  model: 'Simulated receiver',
  serial: null,
  firmware: null,
  simulated: true,
  stableIdentifier: true,
  detected: true,
  configured: true,
  availability: { state: 'free', lifecycle: 'connected', standardState: 'Running', reason: null, owner: null },
  capabilities: 'live',
};

const statusOf = (biasEnabled: boolean | null = false): SdrDeviceStatus => ({
  device: 'sim',
  state: { lifecycle: 'connected', standardState: 'Running', reason: null },
  settings: { frequencyHz: 1_694_100_000, sampleRateSps: 1_000_000, bandwidthHz: null },
  biasTee: { support: 'supported', enabled: biasEnabled, provenance: 'read_back', storedChoice: null },
});

const entry = (id: number, over: Partial<AlignmentEntry> = {}): AlignmentEntry => ({
  id,
  recordedAt: `2026-11-20T10:${String(10 + id).padStart(2, '0')}:00Z`,
  device: 'sim',
  satellite: SAT,
  azimuthDeg: 200 + id,
  elevationDeg: 30 + id,
  skewDeg: null,
  notes: `try ${String(id)}`,
  spectrum: { provenance: 'calculated', snrDb: 3 * id, channelPowerDbfs: -40, level: 'usable' },
  decoder: null,
  ...over,
});

const apiError = (code: string, status = 409, errorClass = 'conflict') =>
  new ApiClientError({ kind: 'api', status, code, errorClass, message: 'English backend text', requestId: 'req-1' });

interface Setup {
  readonly session?: AlignmentAssistantSession | null;
  readonly config?: ConfigDocument;
  readonly pointing?: Pointing | Error;
  readonly entries?: AlignmentEntry[];
  readonly devices?: SdrDevice[];
  readonly bias?: boolean | null;
  readonly signal?: ReturnType<typeof signalOf>;
  readonly compact?: boolean;
  readonly language?: 'pt-BR';
  readonly granted?: readonly string[];
}

function harness(setup: Setup = {}) {
  let stored: AlignmentAssistantSession | null = setup.session ?? null;
  const getAlignmentAssistant = vi.fn<AssistantApi['getAlignmentAssistant']>(() => Promise.resolve({ session: stored }));
  const putAlignmentAssistant = vi.fn<AssistantApi['putAlignmentAssistant']>((request) => {
    stored = {
      startedAt: stored?.startedAt ?? NOW,
      updatedAt: NOW,
      step: request.step,
      satellite: request.satellite ?? null,
      completedAt: request.completed === true ? NOW : null,
    };
    return Promise.resolve({ session: stored });
  });
  const clearAlignmentAssistant = vi.fn<AssistantApi['clearAlignmentAssistant']>(() => {
    const had = stored !== null;
    stored = null;
    return Promise.resolve({ cleared: had });
  });
  const pointing = setup.pointing ?? POINTING;
  const api: AssistantApi = {
    getAlignmentAssistant,
    putAlignmentAssistant,
    clearAlignmentAssistant,
    getConfig: vi.fn(() => Promise.resolve(setup.config ?? config())),
    getOrbital: vi.fn(() => Promise.resolve(OVERVIEW)),
    getSatellites: vi.fn(() => Promise.resolve(LIST)),
    getPointing: vi.fn(() => (pointing instanceof Error ? Promise.reject(pointing) : Promise.resolve(pointing))),
    getAlignmentLog: vi.fn(() => Promise.resolve({ limit: 1000, entries: setup.entries ?? [] })),
    recordAlignment: vi.fn((request: AlignmentEntryRequest) =>
      Promise.resolve(entry(99, { ...request, device: request.device ?? null, satellite: request.satellite ?? null, azimuthDeg: request.azimuthDeg ?? null, elevationDeg: request.elevationDeg ?? null, skewDeg: request.skewDeg ?? null, notes: request.notes ?? '' })),
    ),
    deleteAlignmentEntry: vi.fn((id: number) => Promise.resolve({ deleted: id })),
    getSdrDevices: vi.fn(() => Promise.resolve({ revision: 1, drivers: [], devices: setup.devices ?? [DEVICE] } as unknown as SdrDeviceList)),
    getSdrDeviceStatus: vi.fn(() => Promise.resolve(statusOf(setup.bias === undefined ? false : setup.bias))),
    getAlignmentSignal: vi.fn(() => Promise.resolve(setup.signal ?? signalOf(null, 12))),
  };
  const onOpenTab = vi.fn<(tab: AssistantTab) => void>();
  const onOpenField = vi.fn();
  const subscribeSpectrum = vi.fn(() => () => undefined);
  const live = { api, socket: { subscribeSpectrum } };
  return { api, live, subscribeSpectrum, onOpenTab, onOpenField, putAlignmentAssistant, clearAlignmentAssistant, setup, current: () => stored };
}

const settle = () =>
  act(async () => {
    for (let index = 0; index < 10; index += 1) await Promise.resolve();
  });

async function open(h: ReturnType<typeof harness>) {
  const granted = h.setup.granted;
  const tree = (
    <TestProviders language={h.setup.language}>
      <AlignmentAssistant api={h.api} live={h.live} compact={h.setup.compact ?? true} onOpenTab={h.onOpenTab} onOpenField={h.onOpenField} />
    </TestProviders>
  );
  const view = render(granted === undefined ? tree : <PermissionsProvider granted={new Set(granted)}>{tree}</PermissionsProvider>);
  await settle();
  return view;
}

const click = async (name: string) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};
const next = () => click(en(`${A}next`));
const back = () => click(en(`${A}back`));
const text = (id: string) => screen.getByTestId(id).textContent;
const current = () => document.querySelector('[aria-current="step"]')?.getAttribute('data-testid');

/** Starts the assistant, chooses the satellite and goes to a step (1 to 8). */
async function goTo(h: ReturnType<typeof harness>, target: number) {
  await click(en(`${A}start`));
  fireEvent.change(screen.getByLabelText(en('antennaAlignment.pointing.satelliteLabel')), { target: { value: SAT } });
  await settle();
  for (let step = 1; step < target; step += 1) await next();
  expect(h.putAlignmentAssistant).toHaveBeenCalled();
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('starting and resuming', () => {
  it('offers the eight steps before anything is stored, and starts the session from the first one', async () => {
    const h = harness();
    await open(h);
    expect(screen.getAllByRole('listitem').length).toBe(8);
    expect(h.putAlignmentAssistant).not.toHaveBeenCalled();
    await click(en(`${A}start`));
    expect(h.putAlignmentAssistant).toHaveBeenCalledWith({ step: 1 });
    expect(current()).toBe('step-satellite');
    expect(screen.getByText(en(`${A}progress`, { step: 1, total: 8 }))).toBeTruthy();
  });

  it('resumes where the station says the session is, with the satellite chosen', async () => {
    const h = harness({ session: { startedAt: NOW, updatedAt: NOW, step: 5, satellite: SAT, completedAt: null } });
    await open(h);
    expect(screen.queryByRole('button', { name: en(`${A}start`) })).toBeNull();
    expect(current()).toBe('step-signal');
    expect(screen.getByText(en(`${A}progress`, { step: 5, total: 8 }))).toBeTruthy();
    expect(h.putAlignmentAssistant).not.toHaveBeenCalled();
  });

  it('keeps the place on the server at every step, with the satellite', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 2);
    expect(h.putAlignmentAssistant).toHaveBeenLastCalledWith({ step: 2, satellite: SAT });
    expect(h.current()?.step).toBe(2);
    await back();
    expect(h.putAlignmentAssistant).toHaveBeenLastCalledWith({ step: 1, satellite: SAT });
  });

  it('goes back to an earlier step from the list of steps and not forward', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 3);
    const later = within(screen.getByTestId('step-signal')).getByRole<HTMLButtonElement>('button');
    expect(later.disabled).toBe(true);
    fireEvent.click(within(screen.getByTestId('step-satellite')).getByRole('button'));
    await settle();
    expect(current()).toBe('step-satellite');
  });

  it('shows a refused save and keeps working', async () => {
    const h = harness();
    await open(h);
    h.putAlignmentAssistant.mockRejectedValueOnce(apiError('alignment.invalid_assistant', 400, 'invalidInput'));
    await click(en(`${A}start`));
    expect(screen.getAllByRole('alert').length).toBeGreaterThan(0);
    expect(current()).toBe('step-satellite');
  });

  it('is a real tab of the module', async () => {
    const h = harness();
    render(
      <TestProviders>
        <AntennaAlignmentPage assistantServices={h.api} assistantCompact location={null} />
      </TestProviders>,
    );
    fireEvent.click(screen.getByRole('tab', { name: en('antennaAlignment.tabs.assistant') }));
    await settle();
    expect(screen.getByRole('button', { name: en(`${A}start`) })).toBeTruthy();
    expect(screen.queryByText('Not Implemented')).toBeNull();
  });
});

describe('the first steps', () => {
  it('needs a satellite before it goes on', async () => {
    const h = harness();
    await open(h);
    await click(en(`${A}start`));
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${A}next`) }).disabled).toBe(true);
    expect(text('assistant-blocked')).toBe(en(`${A}blocked.satellite`));
    fireEvent.change(screen.getByLabelText(en('antennaAlignment.pointing.satelliteLabel')), { target: { value: SAT } });
    await settle();
    expect(h.putAlignmentAssistant).toHaveBeenLastCalledWith({ step: 1, satellite: SAT });
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${A}next`) }).disabled).toBe(false);
  });

  it('needs a registered station and never shows its location', async () => {
    const h = harness({ config: config(null) });
    await open(h);
    await goTo(h, 2);
    expect(text('check-station')).toContain(en('antennaAlignment.assistant.checks.station.none'));
    expect(text('assistant-blocked')).toBe(en(`${A}blocked.location`));
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${A}next`) }).disabled).toBe(true);
    await click(en(`${A}openStation`));
    expect(h.onOpenTab).toHaveBeenCalledWith('station');
    await click(en(`${A}openPhone`));
    expect(h.onOpenTab).toHaveBeenCalledWith('phone');
  });

  it('passes the location check when a station is registered, without showing where it is', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 2);
    expect(text('check-station')).toContain(en('antennaAlignment.assistant.checks.station.registered'));
    expect(document.body.textContent).not.toContain('23.5505');
    expect(document.body.textContent).not.toContain('Home Observatory');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${A}next`) }).disabled).toBe(false);
  });
});

describe('calculating the pointing and its pre-checks', () => {
  it('calculates for the chosen satellite when the step opens and lets the operator go on', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 3);
    expect(h.api.getPointing).toHaveBeenCalledWith({ satellite: SAT }, expect.anything());
    expect(screen.getByTestId('check-visible').getAttribute('data-state')).toBe('ok');
    expect(screen.getByTestId('check-orbital').getAttribute('data-state')).toBe('info');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${A}next`) }).disabled).toBe(false);
  });

  it('blocks a satellite that is not visible', async () => {
    const below = pointingWith({ visibility: { state: 'belowHorizon', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 } });
    const h = harness({ pointing: below });
    await open(h);
    await goTo(h, 3);
    expect(screen.getByTestId('check-visible').getAttribute('data-state')).toBe('blocked');
    expect(text('check-visible')).toContain(en('antennaAlignment.assistant.checks.visible.belowHorizon'));
    expect(text('assistant-blocked')).toBe(en(`${A}blocked.notVisible`));
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${A}next`) }).disabled).toBe(true);
  });

  it('says the orbital data are old, as a warning that does not block', async () => {
    const old = pointingWith({ position: { source: 'orbital', nominalLongitudeDeg: null, elements: POINTING_ELEMENTS } });
    const h = harness({ pointing: old });
    await open(h);
    await goTo(h, 3);
    expect(screen.getByTestId('check-orbital').getAttribute('data-state')).toBe('warning');
    expect(text('check-orbital')).toContain(en('antennaAlignment.assistant.checks.orbital.old', { days: 7 }));
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${A}next`) }).disabled).toBe(false);
  });

  it('blocks and links to the Orbit tab when the satellite has no orbital elements', async () => {
    const h = harness({ pointing: apiError('pointing.no_orbital_elements') });
    await open(h);
    await goTo(h, 3);
    expect(screen.getByTestId('check-orbital').getAttribute('data-state')).toBe('blocked');
    expect(screen.getByTestId('pointing-failure')).toBeTruthy();
    expect(text('assistant-blocked')).toBe(en(`${A}blocked.pointing`));
    fireEvent.click(screen.getAllByRole('button', { name: en('antennaAlignment.pointing.openTab.orbit') })[0] as HTMLElement);
    expect(h.onOpenTab).toHaveBeenCalledWith('orbit');
  });

  it('calculates again on request', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 3);
    const before = vi.mocked(h.api.getPointing).mock.calls.length;
    await click(en(`${A}recalculate`));
    expect(vi.mocked(h.api.getPointing).mock.calls.length).toBeGreaterThan(before);
  });
});

describe('the angles and the signal', () => {
  it('embeds the pointing page for the chosen satellite on a wide screen', async () => {
    const h = harness({ compact: false });
    await open(h);
    await goTo(h, 4);
    expect(screen.getByTestId('pointing-result')).toBeTruthy();
    expect(vi.mocked(h.api.getPointing).mock.calls.at(-1)?.[0]).toEqual({ satellite: SAT });
  });

  it('opens the phone pointing page on a phone', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 4);
    expect(screen.queryByTestId('pointing-result')).toBeNull();
    await click(en(`${A}openPhonePointing`));
    expect(h.onOpenTab).toHaveBeenCalledWith('phone');
  });

  it('opens the field signal mode on a phone and shows the receiver checks with the Bias-T safety note', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 5);
    expect(screen.getByTestId('check-receiver').getAttribute('data-state')).toBe('ok');
    expect(text('check-receiver')).toContain('1,694.1');
    expect(text('check-biasTee')).toContain(en('antennaAlignment.assistant.checks.biasTee.off'));
    expect(text('bias-note')).toBe(en('antennaAlignment.assistant.checks.biasTee.note'));
    await click(en(`${A}openField`));
    expect(h.onOpenField).toHaveBeenCalledTimes(1);
  });

  it('warns when the Bias-T is on and only reads it', async () => {
    const h = harness({ bias: true });
    await open(h);
    await goTo(h, 5);
    expect(screen.getByTestId('check-biasTee').getAttribute('data-state')).toBe('warning');
    expect(text('check-biasTee')).toContain(en('antennaAlignment.assistant.checks.biasTee.on'));
    expect(Object.keys(h.api).filter((name) => /^(change|set)/u.test(name))).toEqual([]);
  });

  it('says there is no receiver to watch, or that it is open but not tuned', async () => {
    const none = harness({ devices: [] });
    const view = await open(none);
    await goTo(none, 5);
    expect(screen.getByTestId('check-receiver').getAttribute('data-state')).toBe('blocked');
    expect(text('check-receiver')).toContain(en('antennaAlignment.assistant.checks.receiver.noDevice'));
    view.unmount();

    const untuned = harness();
    vi.mocked(untuned.api.getSdrDeviceStatus).mockResolvedValue({ ...statusOf(false), settings: null });
    const noBand = signalOf(null, null);
    noBand.spectrum.state = 'noBand';
    vi.mocked(untuned.api.getAlignmentSignal).mockResolvedValue(noBand);
    await open(untuned);
    await goTo(untuned, 5);
    expect(screen.getByTestId('check-receiver').getAttribute('data-state')).toBe('warning');
  });
});

describe('recording, comparing and the best alignment', () => {
  const entries = [
    entry(1),
    entry(2, { spectrum: { provenance: 'calculated', snrDb: 12, channelPowerDbfs: -40, level: 'good' }, notes: 'after the mast screw' }),
    entry(3, { satellite: 'other-sat' }),
    entry(4, { notes: `${SUMMARY_PREFIX} an old summary`, spectrum: { provenance: 'calculated', snrDb: 15, channelPowerDbfs: -40, level: 'good' } }),
  ];

  it('embeds the alignment log with the satellite filled in', async () => {
    const h = harness({ entries });
    await open(h);
    await goTo(h, 6);
    await click(en('antennaAlignment.log.open'));
    expect(screen.getByLabelText<HTMLInputElement>(en('antennaAlignment.log.satellite')).value).toBe(SAT);
    fireEvent.change(screen.getByLabelText(en('antennaAlignment.log.azimuth')), { target: { value: '231.5' } });
    await click(en('antennaAlignment.log.record'));
    expect(h.api.recordAlignment).toHaveBeenCalledWith(expect.objectContaining({ satellite: SAT, azimuthDeg: 231.5, device: 'sim' }));
  });

  it('keeps the spectrum measuring while it records, and shows the reading the next position will carry', async () => {
    const h = harness({ entries, signal: signalOf(null, 12) });
    await open(h);
    await goTo(h, 6);
    expect(h.subscribeSpectrum).toHaveBeenCalledWith({ device: 'sim', width: 16, maxFps: 4 }, expect.anything());
    expect(text('live-quality')).toContain(en(`${A}live.reading`, { percent: 80, word: 'GOOD', source: en(`${A}results.sources.spectrum`) }));
  });

  it('says a position recorded now has no reading when nothing is measured, or no receiver is open', async () => {
    const none = harness({ signal: signalOf(null, null) });
    const view = await open(none);
    await goTo(none, 6);
    expect(text('live-none')).toBe(en(`${A}live.none`));
    view.unmount();
    const closed = harness({ devices: [] });
    await open(closed);
    await goTo(closed, 6);
    expect(text('live-none')).toBe(en(`${A}live.noReceiver`));
    expect(closed.subscribeSpectrum).not.toHaveBeenCalled();
  });

  it('compares the positions of this satellite, scored, with the best marked in words, and leaves out other satellites and summaries', async () => {
    const h = harness({ entries });
    await open(h);
    await goTo(h, 7);
    const table = screen.getByTestId('results-table');
    expect(within(table).queryByTestId('result-3')).toBeNull();
    expect(within(table).queryByTestId('result-4')).toBeNull();
    expect(screen.getByTestId('result-2').getAttribute('data-best')).toBe('true');
    expect(screen.getByTestId('result-2').textContent).toContain(en(`${A}results.bestBadge`));
    expect(screen.getByTestId('result-2').textContent).toContain('80 %');
    expect(screen.getByTestId('result-2').textContent).toContain(en(`${A}results.sources.spectrum`));
    expect(screen.getByTestId('result-1').getAttribute('data-best')).toBe('false');
    expect(screen.getByTestId('result-2').textContent).toContain('after the mast screw');
  });

  it('says nothing is recorded yet', async () => {
    const h = harness();
    await open(h);
    await goTo(h, 7);
    expect(screen.getByText(en(`${A}results.emptyTitle`))).toBeTruthy();
  });

  it('shows the best alignment and saves the summary to the log, then finishes', async () => {
    const h = harness({ entries });
    await open(h);
    await goTo(h, 8);
    const best = screen.getByTestId('best-alignment');
    expect(best.textContent).toContain('202');
    expect(best.textContent).toContain('after the mast screw');
    await click(en(`${A}best.saveAndFinish`));
    const [request] = vi.mocked(h.api.recordAlignment).mock.calls.at(-1) ?? [];
    expect(request).toMatchObject({ satellite: SAT, azimuthDeg: 202, elevationDeg: 32 });
    expect(request?.notes?.startsWith(SUMMARY_PREFIX)).toBe(true);
    expect(request?.device).toBeUndefined();
    expect(h.putAlignmentAssistant).toHaveBeenLastCalledWith({ step: 8, satellite: SAT, completed: true });
    expect(screen.getByText(en(`${A}done.title`))).toBeTruthy();
    expect(screen.getByTestId('best-alignment')).toBeTruthy();
  });

  it('finishes without a summary when no position has a reading', async () => {
    const h = harness({ entries: [entry(1, { spectrum: null })] });
    await open(h);
    await goTo(h, 8);
    expect(screen.getByTestId('best-none').textContent).toBe(en(`${A}best.none`));
    await click(en(`${A}best.finish`));
    expect(h.api.recordAlignment).not.toHaveBeenCalled();
    expect(h.putAlignmentAssistant).toHaveBeenLastCalledWith({ step: 8, satellite: SAT, completed: true });
    expect(screen.getByText(en(`${A}done.title`))).toBeTruthy();
  });

  it('can review the steps of a finished session and start a new one', async () => {
    const h = harness({ session: { startedAt: NOW, updatedAt: NOW, step: 8, satellite: SAT, completedAt: NOW }, entries });
    await open(h);
    expect(screen.getByText(en(`${A}done.title`))).toBeTruthy();
    await click(en(`${A}done.review`));
    expect(current()).toBe('step-best');
    expect(screen.queryByText(en(`${A}done.title`))).toBeNull();

    const again = harness({ session: { startedAt: NOW, updatedAt: NOW, step: 8, satellite: SAT, completedAt: NOW }, entries });
    document.body.innerHTML = '';
    await open(again);
    await click(en(`${A}done.again`));
    expect(again.clearAlignmentAssistant).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: en(`${A}start`) })).toBeTruthy();
  });
});

describe('an account that can only look', () => {
  it('moves through the steps without keeping the place or recording anything', async () => {
    const h = harness({ granted: ['antenna.view'], entries: [entry(1)] });
    await open(h);
    expect(screen.getByText(en(`${A}viewOnly`))).toBeTruthy();
    await click(en(`${A}start`));
    fireEvent.change(screen.getByLabelText(en('antennaAlignment.pointing.satelliteLabel')), { target: { value: SAT } });
    await settle();
    for (let index = 0; index < 7; index += 1) await next();
    expect(current()).toBe('step-best');
    expect(h.putAlignmentAssistant).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: en(`${A}best.saveAndFinish`) })).toBeNull();
    expect(screen.queryByRole('button', { name: en(`${A}best.finish`) })).toBeNull();
  });
});

describe('the languages and accessibility', () => {
  it('is written in Brazilian Portuguese', async () => {
    const h = harness({ language: 'pt-BR' });
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: pt(`${A}start`) }));
    await settle();
    expect(screen.getAllByText(pt(`${A}steps.satellite.title`)).length).toBeGreaterThan(0);
    expect(document.body.textContent).toContain(pt(`${A}steps.satellite.text`));
  });

  it('has the same keys in both languages', () => {
    const keys = [...CATALOGS.en.keys()].filter((key) => key.startsWith(A));
    expect(keys.length).toBeGreaterThan(80);
    for (const key of keys) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
  });

  it.each([2, 3, 5, 7, 8])('has no accessibility violation at step %i, in both themes and both languages', async (target) => {
    for (const language of [undefined, 'pt-BR'] as const) {
      const h = harness({ entries: [entry(1), entry(2)], ...(language === undefined ? {} : { language }) });
      const view = await open(h);
      const startName = (language === 'pt-BR' ? pt : en)(`${A}start`);
      fireEvent.click(screen.getByRole('button', { name: startName }));
      await settle();
      fireEvent.change(screen.getByLabelText((language === 'pt-BR' ? pt : en)('antennaAlignment.pointing.satelliteLabel')), { target: { value: SAT } });
      await settle();
      for (let step = 1; step < target; step += 1) {
        fireEvent.click(screen.getByRole('button', { name: (language === 'pt-BR' ? pt : en)(`${A}next`) }));
        await settle();
      }
      for (const theme of ['light', 'dark'] as const) {
        document.documentElement.dataset.theme = theme;
        expect(await accessibilityViolations(document.body), `${language ?? 'en'} ${theme} step ${String(target)}`).toEqual([]);
      }
      delete document.documentElement.dataset.theme;
      view.unmount();
    }
  });

  it('wraps the steps and the checks into one column at 360 px', () => {
    expect(alignmentCss).toMatch(/\.assistant-steps \{[^}]*minmax\(min\(100%, 12rem\), 1fr\)/u);
    expect(alignmentCss).toMatch(/@media \(max-width: 480px\) \{ \.assistant-check \{ grid-template-columns: minmax\(0, 1fr\); \}/u);
  });
});
