// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isOrbitalOverview, isOrbitalPosition, isOrbitalUploadResult } from '../../api/guards';
import type {
  ConfigDocument,
  ConfigSaved,
  OrbitalElements,
  OrbitalOverview,
  OrbitalPosition,
  OrbitalRefreshReport,
  OrbitalUploadResult,
} from '../../api/types';
import { PermissionsProvider } from '../../app/permissions';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { AlignmentInRoute } from '../../test/alignmentRoute';
import type { OrbitApi } from './OrbitPage';
import {
  UPLOAD_LIMIT_BYTES,
  fitsUpload,
  formatOfFile,
  humanAge,
  newerReport,
  orbitalDataWithEnabled,
  readOrbitalData,
  utcTimeOf,
} from './orbitModel';

const en = (key: string, params: Record<string, string | number> = {}) =>
  Object.entries(params).reduce((text, [k, v]) => text.replace(`{${k}}`, String(v)), CATALOGS.en.get(key) ?? key);
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;
const KEY = 'antennaAlignment.orbit.';

const TLE = [
  'ISS (ZARYA)',
  '1 25544U 98067A   26322.51782528  .00016717  00000+0  10270-3 0  9006',
  '2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537',
].join('\n');

const SOURCES = [{ id: 'celestrak', name: 'CelesTrak', url: 'https://celestrak.org/NORAD/elements/gp.php?CATNR={noradId}&FORMAT=json', format: 'omm-json' as const }];

const elements = (patch: Partial<OrbitalElements> = {}): OrbitalElements => ({
  noradId: 41866,
  name: 'GOES 16',
  valid: true,
  problem: null,
  epoch: '2026-11-17T12:00:00Z',
  ageSeconds: 90_000,
  ageState: 'fresh',
  warnAfterDays: 7,
  format: 'omm-json',
  source: 'celestrak',
  fetchedAt: '2026-11-18T12:00:00Z',
  fetchedAgeSeconds: 3600,
  geosynchronous: true,
  inclinationDeg: 0.0123,
  eccentricity: 0.0001234,
  meanMotionRevPerDay: 1.00271,
  raw: '{"NORAD_CAT_ID":41866}',
  ...patch,
});

const report = (patch: Partial<OrbitalRefreshReport> = {}): OrbitalRefreshReport => ({
  trigger: 'manual',
  startedAt: '2026-11-19T12:00:00Z',
  finishedAt: '2026-11-19T12:00:05Z',
  requests: 2,
  stored: [
    { noradId: 41866, source: 'celestrak', outcome: 'inserted' },
    { noradId: 25544, source: 'celestrak', outcome: 'keptNewer' },
  ],
  ignored: 3,
  errors: [{ source: 'celestrak', noradId: 12345, code: 'orbital.fetch_network', detail: 'connection refused' }],
  rejected: [{ position: 4, label: 'BAD SAT', code: 'orbital.bad_checksum', detail: 'a line checksum does not match' }],
  ...patch,
});

function overviewOf(patch: Partial<OrbitalOverview['fetch']> = {}, rest: Partial<Omit<OrbitalOverview, 'fetch'>> = {}): OrbitalOverview {
  return {
    fetch: { enabled: false, available: true, refreshHours: 24, warnAfterDays: 7, sources: SOURCES, running: false, lastRefresh: null, ...patch },
    satellites: [
      { id: 'example-geo-1', name: 'Example Geostationary 1', kind: 'builtin', orbit: 'geostationary', noradId: 41866, elements: elements() },
      {
        id: 'leo-1',
        name: 'LEO One',
        kind: 'operator',
        orbit: 'other',
        noradId: 25544,
        elements: elements({ noradId: 25544, name: 'ISS', ageSeconds: 10 * 86_400, ageState: 'warning', source: 'upload', format: 'tle', geosynchronous: false, raw: TLE }),
      },
      { id: 'leo-2', name: 'No Elements', kind: 'operator', orbit: 'other', noradId: 12345, elements: null },
      { id: 'leo-3', name: 'No Number', kind: 'operator', orbit: 'other', noradId: null, elements: null },
    ],
    other: [
      elements({ noradId: 99999, name: null, raw: 'other raw' }),
      elements({ noradId: 25544, name: 'ISS', ageSeconds: 10 * 86_400, ageState: 'warning', source: 'upload', format: 'tle', geosynchronous: false, raw: TLE }),
    ],
    ...rest,
  };
}

const POSITION: OrbitalPosition = {
  noradId: 25544,
  name: 'ISS',
  time: '2026-11-27T12:00:00Z',
  epoch: '2026-11-17T12:00:00Z',
  offsetSeconds: 10 * 86_400,
  ageState: 'warning',
  warnAfterDays: 7,
  source: 'upload',
  fetchedAt: '2026-11-18T12:00:00Z',
  eci: { xKm: 1, yKm: 2, zKm: 3 },
  eciVelocityKmS: { xKm: 0.1, yKm: 0.2, zKm: 0.3 },
  ecef: { xKm: 1234.5, yKm: -2345.6, zKm: 3456.7 },
  latitudeDeg: -12.3456,
  longitudeDeg: 45.6789,
  altitudeKm: 417.25,
};

const stored = (orbitalData?: Record<string, unknown>, revision = 'r1'): ConfigDocument => ({
  revision,
  restartPending: [],
  settings: {
    antenna: { station: { name: 'Home' }, antenna: { type: 'dish' }, ...(orbitalData === undefined ? {} : { orbitalData }) },
  },
});

const saved = (revision = 'r2'): ConfigSaved => ({ revision, changedSections: ['antenna'], restartPending: [], warnings: [] });

const apiError = (code: string, status: number, errorClass = 'invalid_input') =>
  new ApiClientError({ kind: 'api', status, code, errorClass, message: 'English backend text', requestId: 'req-1' });

interface Setup {
  readonly config?: ConfigDocument;
  readonly overview?: OrbitalOverview;
  readonly save?: ConfigSaved | Error;
  readonly refresh?: OrbitalRefreshReport | Error;
  readonly upload?: OrbitalUploadResult | Error;
  readonly position?: OrbitalPosition | Error;
  readonly remove?: Error;
}

function harness(setup: Setup = {}) {
  const { config = stored(), overview = overviewOf(), save = saved(), refresh = report(), upload, position = POSITION, remove } = setup;
  const outcome = <T,>(value: T | Error) => (value instanceof Error ? Promise.reject(value) : Promise.resolve(value));
  const getConfig = vi.fn<OrbitApi['getConfig']>(() => Promise.resolve(config));
  const saveConfigSection = vi.fn<OrbitApi['saveConfigSection']>(() => outcome(save));
  const getOrbital = vi.fn<OrbitApi['getOrbital']>(() => Promise.resolve(overview));
  const refreshOrbital = vi.fn<OrbitApi['refreshOrbital']>(() => outcome(refresh));
  const uploadOrbital = vi.fn<OrbitApi['uploadOrbital']>(() =>
    outcome(upload ?? { stored: [{ noradId: 25544, source: 'upload', outcome: 'replaced' }], ignored: 1, rejected: [] }),
  );
  const deleteOrbital = vi.fn<OrbitApi['deleteOrbital']>((noradId) => (remove === undefined ? Promise.resolve({ noradId }) : Promise.reject(remove)));
  const getOrbitalPosition = vi.fn<OrbitApi['getOrbitalPosition']>(() => outcome(position));
  return {
    api: { getConfig, saveConfigSection, getOrbital, refreshOrbital, uploadOrbital, deleteOrbital, getOrbitalPosition } satisfies OrbitApi,
    getConfig,
    save: saveConfigSection,
    getOrbital,
    refreshOrbital,
    uploadOrbital,
    deleteOrbital,
    getOrbitalPosition,
  };
}

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <AlignmentInRoute services={h.api} satelliteServices={{ ...h.api, getSatellites: vi.fn() }} orbitServices={h.api} location={null} />
    </TestProviders>,
  );
  fireEvent.click(screen.getByRole('tab', { name: (language === 'pt-BR' ? pt : en)(`antennaAlignment.tabs.orbit`) }));
  await settle();
}

const card = (id: string) => within(screen.getByTestId(id));

afterEach(() => {
  vi.restoreAllMocks();
});

describe('the orbit model', () => {
  it('picks the format of a file from its extension', () => {
    expect(formatOfFile('elements.JSON')).toBe('omm-json');
    expect(formatOfFile('weather.txt')).toBe('tle');
    expect(formatOfFile('stations.3le')).toBe('tle');
    expect(formatOfFile('no-extension')).toBe('tle');
  });

  it('refuses a file over 60 KiB and keeps the request body limit in mind', () => {
    expect(UPLOAD_LIMIT_BYTES).toBe(61_440);
    expect(fitsUpload(UPLOAD_LIMIT_BYTES)).toBe(true);
    expect(fitsUpload(UPLOAD_LIMIT_BYTES + 1)).toBe(false);
  });

  it('rounds an age down to minutes, hours or days', () => {
    expect(humanAge(30)).toEqual({ unit: 'underMinute', count: 0 });
    expect(humanAge(59 * 60 + 59)).toEqual({ unit: 'minutes', count: 59 });
    expect(humanAge(3600)).toEqual({ unit: 'hours', count: 1 });
    expect(humanAge(47 * 3600)).toEqual({ unit: 'hours', count: 47 });
    expect(humanAge(2 * 86_400)).toEqual({ unit: 'days', count: 2 });
    expect(humanAge(-5)).toEqual({ unit: 'underMinute', count: 0 });
  });

  it('accepts only the UTC time the API accepts', () => {
    expect(utcTimeOf('')).toBeUndefined();
    expect(utcTimeOf(' 2026-11-19T12:00:00Z ')).toBe('2026-11-19T12:00:00Z');
    expect(utcTimeOf('2026-11-19T12:00:00')).toBeNull();
    expect(utcTimeOf('2026-11-19T12:00:00+01:00')).toBeNull();
    expect(utcTimeOf('2026-11-19 12:00:00Z')).toBeNull();
    expect(utcTimeOf('2026-13-45T99:00:00Z')).toBeNull();
  });

  it('changes only the switch of the stored object', () => {
    const sources = [{ id: 'a' }];
    expect(orbitalDataWithEnabled({ sources, refreshHours: 6 }, true)).toEqual({ sources, refreshHours: 6, enabled: true });
    expect(orbitalDataWithEnabled(undefined, true)).toEqual({ enabled: true });
    expect(orbitalDataWithEnabled('nonsense', false)).toEqual({ enabled: false });
    expect(readOrbitalData([])).toEqual({});
  });

  it('keeps the more recent report', () => {
    const older = report({ finishedAt: '2026-11-19T10:00:00Z' });
    const newer = report({ finishedAt: '2026-11-19T11:00:00Z' });
    expect(newerReport(older, newer)).toBe(newer);
    expect(newerReport(newer, older)).toBe(newer);
    expect(newerReport(null, older)).toBe(older);
    expect(newerReport(null, null)).toBeNull();
  });
});

describe('the guards of the orbital bodies', () => {
  it('accept the bodies of the contract and refuse a changed shape', () => {
    expect(isOrbitalOverview(overviewOf({ lastRefresh: report() }))).toBe(true);
    expect(isOrbitalOverview({ ...overviewOf(), other: [{ noradId: 1 }] })).toBe(false);
    const broken = overviewOf();
    expect(isOrbitalOverview({ ...broken, fetch: { ...broken.fetch, enabled: 'yes' } })).toBe(false);
    expect(isOrbitalOverview({ ...broken, satellites: [{ ...broken.satellites[0], kind: 'other' }] })).toBe(false);
    expect(isOrbitalPosition(POSITION)).toBe(true);
    expect(isOrbitalPosition({ ...POSITION, ageState: null })).toBe(false);
    expect(isOrbitalPosition({ ...POSITION, ecef: { xKm: 1 } })).toBe(false);
    expect(isOrbitalUploadResult({ stored: [], ignored: 0, rejected: [{ position: 1, label: null, code: 'c', detail: 'd' }] })).toBe(true);
    expect(isOrbitalUploadResult({ stored: [{ noradId: 1, source: 'upload', outcome: 'gone' }], ignored: 0, rejected: [] })).toBe(false);
  });
});

describe('the network policy of the Orbit page', () => {
  it('says the fetch is off by default, keeps the switch off and gives the reason the refresh is disabled', async () => {
    await open(harness());
    expect(screen.getByText(en(`${KEY}source.policy`))).toBeTruthy();
    const toggle = screen.getByRole<HTMLInputElement>('switch', { name: en(`${KEY}source.switch`) });
    expect(toggle.checked).toBe(false);
    const button = screen.getByRole<HTMLButtonElement>('button', { name: en(`${KEY}refresh.button`) });
    expect(button.disabled).toBe(true);
    expect(screen.getByTestId('orbit-refresh-reason').textContent).toBe(en(`${KEY}refresh.reasonOff`));
    expect(button.getAttribute('aria-describedby')).toBe('orbit-refresh-reason');
  });

  it('lists the sources read only, with the placeholder note and the intervals', async () => {
    await open(harness());
    const source = card('orbit-source-celestrak');
    expect(source.getByText('CelesTrak')).toBeTruthy();
    expect(source.getByText(SOURCES[0]?.url ?? '')).toBeTruthy();
    expect(source.getByText(en(`${KEY}source.formats.omm-json`))).toBeTruthy();
    expect(screen.getByText(en(`${KEY}source.placeholderNote`, { placeholder: '{noradId}' }))).toBeTruthy();
    expect(screen.getByText('24 hours')).toBeTruthy();
    expect(screen.getByText('7 days')).toBeTruthy();
    expect(screen.getByText(en(`${KEY}source.editNote`))).toBeTruthy();
    // The sources have no control: only the switch of this card changes the configuration.
    expect(screen.queryByRole('textbox', { name: /URL/u })).toBeNull();
  });

  it('shows the Unsupported state with its reason when the build has no HTTP client', async () => {
    await open(harness({ overview: overviewOf({ available: false, enabled: true }) }));
    const unsupported = screen.getAllByText('Unsupported');
    expect(unsupported.length).toBeGreaterThan(0);
    expect(screen.getByText(en(`${KEY}source.unsupportedReason`))).toBeTruthy();
    expect(screen.getByRole<HTMLInputElement>('switch', { name: en(`${KEY}source.switch`) }).disabled).toBe(true);
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${KEY}refresh.button`) }).disabled).toBe(true);
    expect(screen.getByTestId('orbit-refresh-reason').textContent).toBe(en(`${KEY}refresh.reasonUnavailable`));
  });

  it('saves antenna.orbitalData.enabled with the revision of the document and keeps the sources', async () => {
    const orbitalData = { sources: [{ id: 'mine', name: 'Mine', url: 'https://example.test/{noradId}', format: 'tle' }], refreshHours: 12 };
    const h = harness({ config: stored(orbitalData) });
    await open(h);
    fireEvent.click(screen.getByRole('switch', { name: en(`${KEY}source.switch`) }));
    await settle();
    expect(h.save).toHaveBeenCalledWith(
      'antenna',
      { station: { name: 'Home' }, antenna: { type: 'dish' }, orbitalData: { ...orbitalData, enabled: true } },
      'r1',
    );
    expect(screen.getByText(en(`${KEY}source.saved`))).toBeTruthy();
    expect(screen.getByRole<HTMLInputElement>('switch', { name: en(`${KEY}source.switch`) }).checked).toBe(true);
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${KEY}refresh.button`) }).disabled).toBe(false);
    // The list is read again, and a second change uses the revision the first save answered.
    expect(h.getOrbital).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole('switch', { name: en(`${KEY}source.switch`) }));
    await settle();
    expect(h.save).toHaveBeenLastCalledWith('antenna', expect.objectContaining({ orbitalData: { ...orbitalData, enabled: false } }), 'r2');
  });

  it('reports a change made elsewhere without saving over it', async () => {
    const h = harness({ save: apiError('api.conflict', 412, 'conflict') });
    await open(h);
    fireEvent.click(screen.getByRole('switch', { name: en(`${KEY}source.switch`) }));
    await settle();
    expect(screen.getByText(en(`${KEY}source.conflictTitle`))).toBeTruthy();
    expect(screen.getByRole<HTMLInputElement>('switch', { name: en(`${KEY}source.switch`) }).checked).toBe(false);
  });
});

describe('the refresh of the Orbit page', () => {
  const enabled = () => overviewOf({ enabled: true });

  it('asks for a refresh and shows the report: stored with outcomes, ignored, errors and rejected by code', async () => {
    const h = harness({ overview: enabled() });
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}refresh.button`) }));
    await settle();
    expect(h.refreshOrbital).toHaveBeenCalledTimes(1);
    const view = within(screen.getByTestId('orbit-refresh-report'));
    expect(view.getByText(en(`${KEY}refresh.triggers.manual`))).toBeTruthy();
    expect(view.getByText(en(`${KEY}report.stored`, { norad: '41866', source: 'celestrak', outcome: en(`${KEY}report.outcomes.inserted`) }))).toBeTruthy();
    expect(view.getByText(en(`${KEY}report.stored`, { norad: '25544', source: 'celestrak', outcome: en(`${KEY}report.outcomes.keptNewer`) }))).toBeTruthy();
    expect(view.getByText(en(`${KEY}report.ignored_other`, { count: 3 }))).toBeTruthy();
    // The error and the rejection are shown by code, never the English text the server sent.
    expect(view.getByText(en(`${KEY}refresh.errorSourceSatellite`, { source: 'celestrak', norad: '12345', message: en('errors.orbital.fetch_network') }))).toBeTruthy();
    expect(view.getByText(en(`${KEY}report.rejectedLabeled`, { position: 4, label: 'BAD SAT', message: en('errors.orbital.bad_checksum') }))).toBeTruthy();
    expect(view.queryByText(/connection refused/u)).toBeNull();
    // Requests and times are there too.
    expect(view.getByText('2')).toBeTruthy();
    expect(view.getByText(/Nov 19, 2026.*12:00:05.*UTC/u)).toBeTruthy();
  });

  it('shows the last report of the station and says so when there is none', async () => {
    await open(harness({ overview: overviewOf({ enabled: true, lastRefresh: report({ trigger: 'scheduled' }) }) }));
    expect(within(screen.getByTestId('orbit-refresh-report')).getByText(en(`${KEY}refresh.triggers.scheduled`))).toBeTruthy();
  });

  it('says no refresh has run when there is no report', async () => {
    await open(harness({ overview: enabled() }));
    expect(screen.getByText(en(`${KEY}refresh.none`))).toBeTruthy();
    expect(screen.queryByTestId('orbit-refresh-report')).toBeNull();
  });

  it('shows a running refresh as Running and does not offer another one', async () => {
    await open(harness({ overview: overviewOf({ enabled: true, running: true }) }));
    expect(screen.getByText(en(`${KEY}refresh.running`))).toBeTruthy();
    expect(screen.getByText('Running')).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en(`${KEY}refresh.button`) }).disabled).toBe(true);
    expect(screen.getByTestId('orbit-refresh-reason').textContent).toBe(en(`${KEY}refresh.reasonRunning`));
  });

  it.each([
    ['orbital.fetch_disabled', 403, 'permission_denied'],
    ['orbital.refresh_running', 409, 'conflict'],
    ['orbital.fetch_unavailable', 422, 'unsupported'],
  ])('shows the refusal %s by its code', async (code, status, errorClass) => {
    await open(harness({ overview: enabled(), refresh: apiError(code, status, errorClass) }));
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}refresh.button`) }));
    await settle();
    const alert = screen.getByText(en(`${KEY}refresh.failedTitle`)).closest('.alert');
    expect(alert?.textContent).toContain(en(`errors.${code}`));
    expect(alert?.textContent).not.toContain('English backend text');
  });
});

describe('the upload of a file', () => {
  const chooseFile = async (file: File) => {
    const user = userEvent.setup();
    await user.upload(screen.getByLabelText<HTMLInputElement>(en(`${KEY}upload.file`)), file);
    return user;
  };
  const uploadButton = () => screen.getByRole<HTMLButtonElement>('button', { name: en(`${KEY}upload.button`) });

  it('posts the text of a TLE file with the format tle and shows stored, ignored and rejected', async () => {
    const h = harness({
      upload: {
        stored: [{ noradId: 25544, source: 'upload', outcome: 'replaced' }],
        ignored: 2,
        rejected: [{ position: 3, label: null, code: 'orbital.malformed', detail: 'line 2 is short' }],
      },
    });
    await open(h);
    expect(uploadButton().disabled).toBe(true);
    const user = await chooseFile(new File([TLE], 'stations.tle', { type: 'text/plain' }));
    expect(screen.getByLabelText<HTMLSelectElement>(en(`${KEY}upload.format`)).value).toBe('tle');
    await user.click(uploadButton());
    await waitFor(() => { expect(h.uploadOrbital).toHaveBeenCalledTimes(1); });
    expect(h.uploadOrbital).toHaveBeenCalledWith({ format: 'tle', text: TLE });
    const result = within(await screen.findByTestId('orbit-upload-result'));
    expect(result.getByText(en(`${KEY}report.stored`, { norad: '25544', source: en(`${KEY}report.sourceUpload`), outcome: en(`${KEY}report.outcomes.replaced`) }))).toBeTruthy();
    expect(result.getByText(en(`${KEY}report.ignored_other`, { count: 2 }))).toBeTruthy();
    expect(result.getByText(en(`${KEY}report.rejected`, { position: 3, message: en('errors.orbital.malformed') }))).toBeTruthy();
    // The list of satellites is read again so the new elements appear.
    expect(h.getOrbital).toHaveBeenCalledTimes(2);
  });

  it('picks OMM JSON for a .json file', async () => {
    const h = harness();
    await open(h);
    const user = await chooseFile(new File(['[{"NORAD_CAT_ID":25544}]'], 'gp.json', { type: 'application/json' }));
    expect(screen.getByLabelText<HTMLSelectElement>(en(`${KEY}upload.format`)).value).toBe('omm-json');
    await user.click(uploadButton());
    await waitFor(() => { expect(h.uploadOrbital).toHaveBeenCalledWith({ format: 'omm-json', text: '[{"NORAD_CAT_ID":25544}]' }); });
  });

  it('refuses a file over 60 KiB in the browser, with a message and no request', async () => {
    const h = harness();
    await open(h);
    await chooseFile(new File(['x'.repeat(UPLOAD_LIMIT_BYTES + 1)], 'big.txt', { type: 'text/plain' }));
    expect(screen.getByText(en(`${KEY}upload.tooLarge`))).toBeTruthy();
    expect(uploadButton().disabled).toBe(true);
    expect(h.uploadOrbital).not.toHaveBeenCalled();
  });

  it('shows the error of the server by its code, not the text it sent', async () => {
    const h = harness({ upload: apiError('orbital.no_elements', 422) });
    await open(h);
    const user = await chooseFile(new File(['hello'], 'notes.txt', { type: 'text/plain' }));
    await user.click(uploadButton());
    const alert = (await screen.findByText(en(`${KEY}upload.failedTitle`))).closest('.alert');
    expect(alert?.textContent).toContain(en('errors.orbital.no_elements'));
    expect(alert?.textContent).not.toContain('English backend text');
    expect(screen.queryByTestId('orbit-upload-result')).toBeNull();
  });
});

describe('the orbital elements on the Orbit tab (task 341)', () => {
  it('says the elements of the tracked satellites are on the Satellite tab, with a link there', async () => {
    await open(harness());
    const moved = screen.getByTestId('orbit-moved');
    expect(moved.textContent).toContain(en(`${KEY}satellites.moved_other`, { count: 4 }));
    expect(within(moved).getByRole('link', { name: en(`${KEY}satellites.movedLink`) })).toHaveAttribute('href', '/antenna-alignment/satellite');
    // The tracked satellites are not listed here any more.
    expect(screen.queryByTestId('orbit-satellite-leo-1')).toBeNull();
    expect(screen.queryByText('LEO One')).toBeNull();
  });

  it('shows the age next to the elements and the standard Warning state for old ones', async () => {
    await open(harness());
    const fresh = card('orbit-other-99999');
    expect(fresh.getByTestId('orbit-age-99999').textContent).toContain('25 hours');
    expect(fresh.getByText(en(`${KEY}elements.fresh`))).toBeTruthy();
    expect(fresh.queryByText('Warning')).toBeNull();
    expect(fresh.getByText(/Nov 17, 2026.*12:00:00.*UTC/u)).toBeTruthy();
    const old = card('orbit-other-25544');
    expect(old.getByTestId('orbit-age-25544').textContent).toContain('10 days');
    expect(old.getByText('Warning')).toBeTruthy();
    expect(old.getByText(en(`${KEY}elements.oldReason`, { days: 7 }))).toBeTruthy();
    expect(old.getByText(en(`${KEY}report.sourceUpload`))).toBeTruthy();
    expect(old.getByText(en(`${KEY}elements.revPerDay`, { value: '1.00271' }))).toBeTruthy();
  });

  it('shows the original text in a collapsible block', async () => {
    await open(harness());
    const details = within(screen.getByTestId('orbit-other-25544')).getByText(en(`${KEY}elements.raw`)).closest('details');
    expect(details).not.toBeNull();
    expect(details?.open).toBe(false);
    const raw = within(details as HTMLElement).getByRole('region', { name: en(`${KEY}elements.raw`) });
    expect(raw.tagName).toBe('PRE');
    expect(raw.textContent).toBe(TLE);
  });

  it('shows an invalid stored set as such, with the reason, and no position action', async () => {
    const bad = elements({ noradId: 25544, name: 'ISS', valid: false, problem: 'orbital.bad_checksum', epoch: null, ageSeconds: null, ageState: null, geosynchronous: null, inclinationDeg: null, eccentricity: null, meanMotionRevPerDay: null });
    const base = overviewOf();
    const overview = { ...base, other: base.other.map((set) => (set.noradId === 25544 ? bad : set)) };
    await open(harness({ overview }));
    const view = card('orbit-other-25544');
    expect(view.getByText('Error')).toBeTruthy();
    expect(view.getByText(en(`${KEY}elements.invalidReason`, { reason: en('errors.orbital.bad_checksum') }))).toBeTruthy();
    expect(view.queryByTestId('orbit-age-25544')).toBeNull();
    expect(view.queryByRole('button', { name: /Position now/u })).toBeNull();
    expect(view.getByRole('button', { name: en(`${KEY}delete.label`, { name: 'ISS' }) })).toBeTruthy();
  });

  it('lists the sets of satellites that are not registered, with their delete action', async () => {
    await open(harness());
    expect(screen.getByRole('heading', { name: en(`${KEY}satellites.otherTitle`) })).toBeTruthy();
    const other = card('orbit-other-99999');
    expect(other.getByText(en(`${KEY}satellites.otherName`, { norad: '99999' }))).toBeTruthy();
    expect(other.getByRole('button', { name: en(`${KEY}delete.label`, { name: en(`${KEY}satellites.otherName`, { norad: '99999' }) }) })).toBeTruthy();
  });

  it('says nothing is tracked when the list is empty and shows no heading for other sets', async () => {
    await open(harness({ overview: overviewOf({}, { satellites: [], other: [] }) }));
    expect(screen.getByText(en(`${KEY}satellites.empty`))).toBeTruthy();
    expect(screen.queryByText(en(`${KEY}satellites.otherTitle`))).toBeNull();
    expect(screen.queryByLabelText(en(`${KEY}satellites.timeLabel`))).toBeNull();
  });
});

describe('the position from the elements', () => {
  const positionButton = (name: string) => screen.getByRole<HTMLButtonElement>('button', { name: en(`${KEY}position.buttonLabel`, { name }) });

  it('shows the position with the epoch, the offset from it and the age flag, labelled as approximate', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(positionButton('ISS'));
    await settle();
    expect(h.getOrbitalPosition).toHaveBeenCalledWith(25544, undefined);
    const view = within(screen.getByTestId('orbit-position'));
    expect(view.getByText(en(`${KEY}position.title`))).toBeTruthy();
    expect(view.getByText(en(`${KEY}position.note`))).toBeTruthy();
    expect(view.getByText(/Nov 17, 2026.*12:00:00.*UTC/u)).toBeTruthy();
    expect(view.getByTestId('orbit-position-offset').textContent).toBe(en(`${KEY}position.after`, { age: '10 days' }));
    expect(view.getByText('Warning')).toBeTruthy();
    expect(view.getByText(en(`${KEY}position.warningText`, { days: 7 }))).toBeTruthy();
    expect(view.getByText('-12.3456°')).toBeTruthy();
    expect(view.getByText('45.6789°')).toBeTruthy();
    expect(view.getByText('417.3 km')).toBeTruthy();
    expect(view.getByText('x 1,234.5 km, y -2,345.6 km, z 3,456.7 km')).toBeTruthy();
  });

  it('shows no Warning for a position near the epoch and says "at the epoch"', async () => {
    const h = harness({ position: { ...POSITION, ageState: 'fresh', offsetSeconds: 12, time: '2026-11-17T12:00:12Z' } });
    await open(h);
    fireEvent.click(positionButton('ISS'));
    await settle();
    const view = within(screen.getByTestId('orbit-position'));
    expect(view.queryByText('Warning')).toBeNull();
    expect(view.getByTestId('orbit-position-offset').textContent).toBe(en(`${KEY}position.atEpoch`));
    expect(view.getByText(en(`${KEY}elements.fresh`))).toBeTruthy();
  });

  it('says before the epoch for a time before it', async () => {
    const h = harness({ position: { ...POSITION, offsetSeconds: -3 * 3600, ageState: 'fresh' } });
    await open(h);
    fireEvent.click(positionButton('ISS'));
    await settle();
    expect(screen.getByTestId('orbit-position-offset').textContent).toBe(en(`${KEY}position.before`, { age: '3 hours' }));
  });

  it('sends a typed UTC time as the at parameter and refuses another format before any request', async () => {
    const h = harness();
    await open(h);
    const input = screen.getByLabelText(en(`${KEY}satellites.timeLabel`));
    fireEvent.change(input, { target: { value: '2026-11-19 12:00' } });
    expect(screen.getByText(en(`${KEY}satellites.timeInvalid`))).toBeTruthy();
    expect(positionButton('ISS').disabled).toBe(true);
    fireEvent.change(input, { target: { value: '2026-11-19T12:00:00Z' } });
    expect(positionButton('ISS').disabled).toBe(false);
    fireEvent.click(positionButton('ISS'));
    await settle();
    expect(h.getOrbitalPosition).toHaveBeenCalledTimes(1);
    expect(h.getOrbitalPosition).toHaveBeenCalledWith(25544, '2026-11-19T12:00:00Z');
  });

  it('shows the error of the server by its code', async () => {
    const h = harness({ position: apiError('orbital.time_out_of_range', 400) });
    await open(h);
    fireEvent.click(positionButton('ISS'));
    await settle();
    const alert = screen.getByText(en(`${KEY}position.failedTitle`)).closest('.alert');
    expect(alert?.textContent).toContain(en('errors.orbital.time_out_of_range'));
    expect(screen.queryByTestId('orbit-position')).toBeNull();
  });
});

describe('deleting stored elements', () => {
  const deleteButton = (name: string) => screen.getByRole('button', { name: en(`${KEY}delete.label`, { name }) });

  it('asks first, and deletes only after the confirmation', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(deleteButton('ISS'));
    const dialog = within(screen.getByRole('dialog'));
    expect(dialog.getByText(en(`${KEY}delete.text`, { name: 'ISS', norad: '25544' }))).toBeTruthy();
    expect(h.deleteOrbital).not.toHaveBeenCalled();
    fireEvent.click(dialog.getByRole('button', { name: en('common.cancel') }));
    await settle();
    expect(h.deleteOrbital).not.toHaveBeenCalled();
    expect(screen.queryByRole('dialog')).toBeNull();
    fireEvent.click(deleteButton('ISS'));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: en(`${KEY}delete.button`) }));
    await settle();
    expect(h.deleteOrbital).toHaveBeenCalledWith(25544);
    // The list is read again.
    expect(h.getOrbital).toHaveBeenCalledTimes(2);
  });

  it('shows why the elements were not deleted, by code', async () => {
    const h = harness({ remove: apiError('orbital.not_found', 404, 'not_found') });
    await open(h);
    fireEvent.click(deleteButton('ISS'));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: en(`${KEY}delete.button`) }));
    await settle();
    const alert = screen.getByText(en(`${KEY}delete.failedTitle`)).closest('.alert');
    expect(alert?.textContent).toContain(en('errors.orbital.not_found'));
  });
});

describe('the loading of the page', () => {
  it('shows the error of the list with a retry', async () => {
    const h = harness();
    h.getOrbital.mockRejectedValueOnce(apiError('api.internal_error', 500, 'internal'));
    await open(h);
    expect(screen.getByRole('button', { name: en('errorBlock.retry') })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: en('errorBlock.retry') }));
    await settle();
    expect(screen.getByText(en(`${KEY}source.title`))).toBeTruthy();
  });
});

describe('languages and accessibility', () => {
  it('has no missing text in Brazilian Portuguese and shows the page in it', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const h = harness({ overview: overviewOf({ enabled: true, lastRefresh: report() }) });
    await open(h, 'pt-BR');
    fireEvent.click(screen.getByRole('button', { name: pt(`${KEY}position.buttonLabel`).replace('{name}', 'ISS') }));
    await settle();
    expect(screen.getByText(pt(`${KEY}source.title`))).toBeTruthy();
    expect(screen.getByText(pt(`${KEY}source.policy`))).toBeTruthy();
    expect(screen.getByTestId('orbit-moved').textContent).toContain(pt(`${KEY}satellites.moved_other`).replace('{count}', '4'));
    expect(screen.getByTestId('orbit-position')).toBeTruthy();
    const missing = warn.mock.calls.filter((call) => String(call[0]).startsWith('Missing translation'));
    expect(missing).toEqual([]);
  });

  it('has a text for every error code the orbital API can send, in both languages', () => {
    const codes = [
      'bad_checksum', 'elements_unreadable', 'epoch_implausible', 'epoch_in_future', 'fetch_disabled', 'fetch_network',
      'fetch_not_text', 'fetch_status', 'fetch_timeout', 'fetch_too_large', 'fetch_unavailable', 'input_too_large',
      'input_too_many', 'invalid_elements', 'invalid_time', 'malformed', 'no_elements', 'norad_out_of_range', 'not_found',
      'not_json', 'propagation_failed', 'refresh_running', 'time_out_of_range', 'unknown_format',
    ];
    for (const code of codes) {
      expect(CATALOGS.en.has(`errors.orbital.${code}`), `en ${code}`).toBe(true);
      expect(CATALOGS['pt-BR'].has(`errors.orbital.${code}`), `pt-BR ${code}`).toBe(true);
    }
  });

  it('has the same texts for the orbit keys in both languages', () => {
    const keys = [...CATALOGS.en.keys()].filter((key) => key.startsWith('antennaAlignment.orbit.') || key.startsWith('errors.orbital.'));
    expect(keys.length).toBeGreaterThan(100);
    for (const key of keys) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
  });

  it.each([undefined, 'pt-BR' as const])('has no accessibility violation in the light and dark themes (%s)', async (language) => {
    const h = harness({ overview: overviewOf({ enabled: true, lastRefresh: report() }) });
    await open(h, language);
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });

  it('has no accessibility violation with a position, an upload result and the unsupported state shown', async () => {
    const h = harness({ overview: overviewOf({ enabled: true, available: false }) });
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}position.buttonLabel`, { name: 'ISS' }) }));
    await settle();
    expect(screen.getByTestId('orbit-position')).toBeTruthy();
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the orbit screen permissions', () => {
  function openWith(h: ReturnType<typeof harness>, granted: readonly string[]) {
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(granted)}>
          <AlignmentInRoute services={h.api} satelliteServices={{ ...h.api, getSatellites: vi.fn() }} orbitServices={h.api} location={null} />
        </PermissionsProvider>
      </TestProviders>,
    );
    fireEvent.click(screen.getByRole('tab', { name: en('antennaAlignment.tabs.orbit') }));
    return settle();
  }

  it('shows the elements without the refresh, upload and delete controls to a user without satellites.manage', async () => {
    await openWith(harness(), ['antenna.view', 'satellites.view']);
    expect(screen.queryByRole('button', { name: en('antennaAlignment.orbit.refresh.button') })).toBeNull();
    expect(screen.queryByRole('button', { name: en('antennaAlignment.orbit.upload.button') })).toBeNull();
    expect(screen.queryByRole('button', { name: /Delete/ })).toBeNull();
  });

  it('shows the refresh and upload controls to a user with satellites.manage', async () => {
    await openWith(harness(), ['antenna.view', 'satellites.view', 'satellites.manage']);
    expect(screen.getByRole('button', { name: en('antennaAlignment.orbit.refresh.button') })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: en('antennaAlignment.orbit.upload.button') })).toBeInTheDocument();
  });
});
