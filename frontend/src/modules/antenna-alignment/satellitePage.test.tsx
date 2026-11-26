// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import listSample from '../../../../tests/data/api/satellites-list.json';
import { ApiClientError } from '../../api/errors';
import { isSatelliteProfileView } from '../../api/guards';
import type { ConfigDocument, ConfigSaved, OrbitalElements, OrbitalOverview, OrbitalPosition, SatelliteList } from '../../api/types';
import { PermissionsProvider } from '../../app/permissions';
import { CATALOGS } from '../../i18n/catalog';
import { LAYOUT_STYLE_KEY, type LayoutStyle } from '../../shared/layoutStyle';
import { AlignmentInRoute, alignmentRouter } from '../../test/alignmentRoute';
import { accessibilityViolations } from '../../test/axe';
import { installMatchMedia } from '../../test/matchMedia';
import { TestProviders } from '../../test/providers';
import type { SatelliteApi } from './SatellitePage';
import {
  EMPTY_POINTING_FORM,
  candidates,
  fieldOfPath,
  geostationaryElevationDeg,
  otherPointingKeys,
  pointingObject,
  readPointing,
  satelliteFromForm,
  stationPosition,
  visibilityOf,
} from './satelliteModel';

const LIST = listSample as SatelliteList;

/** The station of the tests is in São Paulo; the sample satellites are at 75 degrees west. */
const STATION = { name: 'Home', latitude: -23.55, longitude: -46.63 };

const stored = (pointing?: Record<string, unknown>, station: Record<string, unknown> | null = STATION, revision = 'r1'): ConfigDocument => ({
  revision,
  restartPending: [],
  settings: { antenna: { ...(station === null ? { station: {} } : { station }), antenna: { type: 'dish' }, ...(pointing === undefined ? {} : { pointing }) } },
});

const saved = (revision = 'r2'): ConfigSaved => ({ revision, changedSections: ['antenna'], restartPending: [], warnings: [] });

/** An operator satellite in another orbit, with a NORAD number: the elements tests use it. */
const LEO = { satellites: [{ id: 'leo-1', name: 'LEO One', orbit: 'other', noradId: 25544 }] };

const LEO_ELEMENTS: OrbitalElements = {
  noradId: 25544,
  name: 'ISS',
  valid: true,
  problem: null,
  epoch: '2026-11-17T12:00:00Z',
  ageSeconds: 10 * 86_400,
  ageState: 'warning',
  warnAfterDays: 7,
  format: 'tle',
  source: 'upload',
  fetchedAt: '2026-11-18T12:00:00Z',
  fetchedAgeSeconds: 3600,
  geosynchronous: false,
  inclinationDeg: 51.6416,
  eccentricity: 0.0006703,
  meanMotionRevPerDay: 1.00271,
  raw: 'raw tle',
};

/** The orbital overview: the two built-in satellites (no NORAD number) and LEO One with `elements`. */
function overviewWith(elements: OrbitalElements | null = LEO_ELEMENTS): OrbitalOverview {
  return {
    fetch: { enabled: false, available: true, refreshHours: 24, warnAfterDays: 7, sources: [], running: false, lastRefresh: null },
    satellites: [
      { id: 'example-geo-1', name: 'Example Geostationary 1 (synthetic)', kind: 'builtin', orbit: 'geostationary', noradId: null, elements: null },
      { id: 'silent-1', name: 'Silent Example (synthetic)', kind: 'builtin', orbit: 'geostationary', noradId: null, elements: null },
      { id: 'leo-1', name: 'LEO One', kind: 'operator', orbit: 'other', noradId: 25544, elements },
    ],
    other: [],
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

function harness(
  initial: ConfigDocument = stored(),
  outcome: ConfigSaved | Error = saved(),
  list: SatelliteList = LIST,
  overview: OrbitalOverview = overviewWith(),
) {
  const load = vi.fn<SatelliteApi['getConfig']>(() => Promise.resolve(initial));
  // Each save answers with the next revision, as the server does.
  let next = 1;
  const save = vi.fn<SatelliteApi['saveConfigSection']>(() => {
    next += 1;
    return outcome instanceof Error ? Promise.reject(outcome) : Promise.resolve({ ...outcome, revision: `r${String(next)}` });
  });
  const satellites = vi.fn<SatelliteApi['getSatellites']>(() => Promise.resolve(list));
  const getOrbital = vi.fn<SatelliteApi['getOrbital']>(() => Promise.resolve(overview));
  const getOrbitalPosition = vi.fn<SatelliteApi['getOrbitalPosition']>(() => Promise.resolve(POSITION));
  const deleteOrbital = vi.fn<SatelliteApi['deleteOrbital']>((noradId) => Promise.resolve({ noradId }));
  return {
    api: { getConfig: load, saveConfigSection: save, getSatellites: satellites, getOrbital, getOrbitalPosition, deleteOrbital } satisfies SatelliteApi,
    load,
    save,
    satellites,
    getOrbital,
    getOrbitalPosition,
    deleteOrbital,
  };
}

const en = (key: string, params: Record<string, string | number> = {}) =>
  Object.entries(params).reduce((text, [k, v]) => text.replace(`{${k}}`, String(v)), CATALOGS.en.get(key) ?? key);
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });

interface OpenOptions {
  readonly language?: 'pt-BR' | undefined;
  /** The address to start at: the list of the Satellite tab by default. */
  readonly path?: string | undefined;
  readonly style?: LayoutStyle | undefined;
}

/** The module at an address of the Satellite tab, in a layout style chosen by hand (list + detail by default). */
async function open(h: ReturnType<typeof harness>, { language, path = '/antenna-alignment/satellite', style = 'list-detail' }: OpenOptions = {}) {
  window.localStorage.setItem(LAYOUT_STYLE_KEY, style);
  const view = render(
    <TestProviders language={language}>
      <AlignmentInRoute services={h.api} satelliteServices={h.api} location={null} path={path} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return view;
}

/** The satellite dialog (task 297, ADR-035): only a new satellite is defined in it since task 341. */
const formScope = () => within(screen.getByRole('dialog'));

/** Opens the dialog of a new satellite. */
const openNew = () => {
  fireEvent.click(screen.getAllByRole('button', { name: en('antennaAlignment.satellite.formTitleNew') })[0] as HTMLElement);
};

const type = (label: string, value: string) => {
  fireEvent.change(formScope().getByLabelText(new RegExp(`^${label.replace(/[()]/gu, '\\$&')}$`, 'u')), { target: { value } });
};

describe('the elevation of a geostationary satellite', () => {
  it('is 90 degrees under the satellite and below the horizon on the far side of the Earth', () => {
    expect(geostationaryElevationDeg(0, -75, -75)).toBeCloseTo(90, 6);
    expect(geostationaryElevationDeg(0, 105, -75)).toBeLessThan(0);
  });

  it('matches a known case: São Paulo looking at 75 degrees west', () => {
    expect(geostationaryElevationDeg(-23.55, -46.63, -75.2)).toBeCloseTo(47.8, 0);
  });

  it('is negative beyond the limit of the visible disk', () => {
    // A station at 81.3 degrees of central angle is the edge; 85 degrees is already below.
    expect(geostationaryElevationDeg(0, -75 + 85, -75)).toBeLessThan(0);
    expect(geostationaryElevationDeg(0, -75 + 75, -75)).toBeGreaterThan(0);
  });
});

describe('the satellite model', () => {
  it('lists the built-in profiles first and the operator satellites after them', () => {
    const { list, shadowed } = candidates(LIST.profiles, {
      satellites: [{ id: 'my-sat', name: 'Mine', orbit: 'geostationary', longitudeDegrees: -63.5 }],
    });
    expect(list.map((c) => [c.id, c.source])).toEqual([
      ['example-geo-1', 'builtin'],
      ['silent-1', 'builtin'],
      ['my-sat', 'operator'],
    ]);
    expect(shadowed).toEqual([]);
    expect(list[0]?.status).toBe('transmitting');
    expect(list[2]?.status).toBeNull();
  });

  it('never lets an operator satellite hide a built-in one', () => {
    const { list, shadowed } = candidates(LIST.profiles, {
      satellites: [{ id: 'silent-1', name: 'Fake', orbit: 'geostationary', longitudeDegrees: 0 }],
    });
    expect(list.filter((c) => c.id === 'silent-1')).toHaveLength(1);
    expect(list.find((c) => c.id === 'silent-1')?.source).toBe('builtin');
    expect(shadowed).toEqual(['silent-1']);
  });

  it('reads nothing from a section without a record and skips unreadable entries', () => {
    expect(readPointing(undefined)).toEqual({ target: null, satellites: [] });
    expect(readPointing({ target: 'a', satellites: [1, { id: 'b' }, { id: 'c', name: 'C', orbit: 'other', noradId: 7 }] })).toEqual({
      target: 'a',
      satellites: [expect.objectContaining({ id: 'c', orbit: 'other', noradId: 7 })],
    });
  });

  it('flags a geostationary satellite below the horizon and says when it cannot tell', () => {
    const station = stationPosition(STATION);
    const [near] = candidates(LIST.profiles, undefined).list;
    if (near === undefined) throw new Error('the sample has a satellite');
    expect(visibilityOf(near, station).state).toBe('visible');
    const far = { ...near, longitudeDegrees: 100 };
    expect(visibilityOf(far, station).state).toBe('belowHorizon');
    expect(visibilityOf(near, null)).toEqual({ state: 'unknown', reason: 'noStation' });
    expect(visibilityOf({ ...near, orbit: 'other', longitudeDegrees: null }, station)).toEqual({ state: 'unknown', reason: 'orbit' });
    expect(stationPosition({ name: 'x', latitude: 1 })).toBeNull();
  });

  it('validates an operator satellite like the server', () => {
    const geo = { ...EMPTY_POINTING_FORM, id: 'my-sat', name: ' Mine ', longitude: '-63,5', notes: ' n ' };
    expect(satelliteFromForm(geo, [])).toEqual({
      ok: true,
      satellite: { id: 'my-sat', name: 'Mine', orbit: 'geostationary', longitudeDegrees: -63.5, notes: 'n' },
    });
    const other = { ...EMPTY_POINTING_FORM, id: 'leo-1', name: 'Leo', orbit: 'other' as const, norad: '25544' };
    expect(satelliteFromForm(other, [])).toEqual({ ok: true, satellite: { id: 'leo-1', name: 'Leo', orbit: 'other', noradId: 25544 } });
    const bad = (form: Partial<typeof geo>, taken: string[] = []) => {
      const result = satelliteFromForm({ ...geo, ...form }, taken);
      return result.ok ? {} : result.problems;
    };
    expect(bad({ id: '' })).toEqual({ id: 'required' });
    expect(bad({ id: 'Bad Id' })).toEqual({ id: 'invalidId' });
    expect(bad({}, ['my-sat'])).toEqual({ id: 'duplicateId' });
    expect(bad({ name: '' })).toEqual({ name: 'required' });
    expect(bad({ name: 'x'.repeat(65) })).toEqual({ name: 'tooLong' });
    expect(bad({ longitude: '' })).toEqual({ longitude: 'required' });
    expect(bad({ longitude: '181' })).toEqual({ longitude: 'invalidLongitude' });
    expect(bad({ notes: 'x'.repeat(501) })).toEqual({ notes: 'tooLong' });
    expect(satelliteFromForm({ ...other, norad: '' }, [])).toEqual({ ok: false, problems: { norad: 'required' } });
    expect(satelliteFromForm({ ...other, norad: '0' }, [])).toEqual({ ok: false, problems: { norad: 'invalidNorad' } });
    expect(satelliteFromForm({ ...other, norad: '1.5' }, [])).toEqual({ ok: false, problems: { norad: 'invalidNorad' } });
  });

  it('stores nothing for an empty record and maps server paths to fields', () => {
    expect(pointingObject(null, [])).toEqual({});
    expect(pointingObject('a', [{ id: 'a' }])).toEqual({ target: 'a', satellites: [{ id: 'a' }] });
    // The declination of task 111 is kept when the page saves; the target and the satellites are not "other".
    expect(
      otherPointingKeys({ target: 'a', satellites: [], magneticDeclinationDeg: -21.5, magneticDeclinationSource: 'NOAA' }),
    ).toEqual({ magneticDeclinationDeg: -21.5, magneticDeclinationSource: 'NOAA' });
    expect(otherPointingKeys(null)).toEqual({});
    expect(fieldOfPath('antenna.pointing.satellites.0.noradId')).toBe('norad');
    expect(fieldOfPath('antenna.pointing.satellites.2.longitudeDegrees')).toBe('longitude');
    expect(fieldOfPath('antenna.pointing.satellites.1.id')).toBe('id');
    expect(fieldOfPath('antenna.pointing.satellites')).toBe('list');
  });

  it('accepts a profile with the pointing fields and one without them', () => {
    const [view] = LIST.profiles;
    if (view === undefined) throw new Error('the sample has a profile');
    expect(isSatelliteProfileView(view)).toBe(true);
    const full = {
      ...view,
      profile: {
        ...view.profile,
        noradId: { value: 41866, source: 's', verifiedOn: '2026-11-19' },
        pointingNotes: 'n',
      },
    };
    expect(isSatelliteProfileView(full)).toBe(true);
    expect(isSatelliteProfileView({ ...full, profile: { ...full.profile, noradId: { value: 'x' } } })).toBe(false);
    expect(isSatelliteProfileView({ ...full, profile: { ...full.profile, pointingNotes: 3 } })).toBe(false);
  });
});

describe('the Satellite tab as a collection (task 341)', () => {
  beforeEach(() => {
    window.localStorage.clear();
    installMatchMedia(false);
  });

  it('has an address: the tab opens /antenna-alignment/satellite and the Station tab the base address', async () => {
    const h = harness();
    render(
      <TestProviders>
        <AlignmentInRoute services={h.api} satelliteServices={h.api} location={null} />
      </TestProviders>,
    );
    fireEvent.click(screen.getByRole('tab', { name: en('antennaAlignment.tabs.satellite') }));
    await settle();
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment/satellite');
    expect(screen.getAllByText('Example Geostationary 1 (synthetic)').length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole('tab', { name: en('antennaAlignment.tabs.station') }));
    await settle();
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment');
    // The back button returns to the former tab.
    await act(async () => {
      await alignmentRouter.current?.navigate(-1);
    });
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.satellite'), selected: true })).toBeTruthy();
  });

  it('opens the Station for an address that names no tab', async () => {
    await open(harness(), { path: '/antenna-alignment/nothing' });
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment');
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.station'), selected: true })).toBeTruthy();
  });

  it('lists built-in satellites with their verified data and says nothing is selected', async () => {
    await open(harness(), { path: '/antenna-alignment/satellite/example-geo-1' });
    expect(screen.getByTestId('satellite-status').textContent).toBe(en('antennaAlignment.satellite.noTarget'));
    expect(screen.getByText(en('antennaAlignment.satellite.builtin'))).toBeTruthy();
    expect(screen.getAllByText(/Synthetic test data/u).length).toBeGreaterThan(0);
    expect(screen.getByTestId('visibility-example-geo-1').textContent).toContain('48°');
    // One page header: the module's; the satellites draw none of their own.
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
  });

  it('selects a satellite by saving the target and keeps the station and the antenna as stored', async () => {
    const h = harness();
    await open(h, { path: '/antenna-alignment/satellite/example-geo-1' });
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.select') }));
    await settle();
    expect(h.save).toHaveBeenCalledWith(
      'antenna',
      { station: STATION, antenna: { type: 'dish' }, pointing: { target: 'example-geo-1' } },
      'r1',
    );
    expect(screen.getByTestId('satellite-status').textContent).toContain('Example Geostationary 1');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: en('antennaAlignment.satellite.selected') }).disabled).toBe(true);
    expect(screen.getAllByText(en('antennaAlignment.satellite.targetTag', { source: en('antennaAlignment.orbit.satellites.kinds.builtin') })).length).toBeGreaterThan(0);
  });

  it('warns when the selected satellite is not transmitting, and shows it as Stopped', async () => {
    await open(harness(stored({ target: 'silent-1' })), { path: '/antenna-alignment/satellite/silent-1' });
    expect(screen.getByText(en('antennaAlignment.satellite.notTransmittingTitle'))).toBeTruthy();
    expect(screen.getAllByText('Stopped').length).toBeGreaterThan(0);
  });

  it('flags a selected satellite below the horizon', async () => {
    const pointing = { target: 'far', satellites: [{ id: 'far', name: 'Far side', orbit: 'geostationary', longitudeDegrees: 100 }] };
    await open(harness(stored(pointing)), { path: '/antenna-alignment/satellite/far' });
    expect(screen.getByText(en('antennaAlignment.satellite.belowAlertTitle'))).toBeTruthy();
    expect(screen.getByTestId('visibility-far').textContent).toContain(en('antennaAlignment.satellite.belowHorizon', { value: '' }).slice(0, 20));
  });

  it('does not calculate the visibility without a registered station', async () => {
    await open(harness(stored(undefined, null)), { path: '/antenna-alignment/satellite/example-geo-1' });
    expect(screen.getByText(en('antennaAlignment.satellite.stationHint'))).toBeTruthy();
    expect(screen.getByTestId('visibility-example-geo-1').textContent).toBe(en('antennaAlignment.satellite.unknownNoStation'));
  });

  it('reports a selected satellite that is no longer listed, and an operator satellite a built-in one hides', async () => {
    const pointing = { target: 'gone', satellites: [{ id: 'silent-1', name: 'Fake', orbit: 'geostationary', longitudeDegrees: 0 }] };
    await open(harness(stored(pointing)));
    expect(screen.getByTestId('satellite-status').textContent).toBe(en('antennaAlignment.satellite.staleTarget', { id: 'gone' }));
    expect(screen.getByText(en('antennaAlignment.satellite.shadowed', { id: 'silent-1' }))).toBeTruthy();
  });

  it('adds an operator satellite in its dialog, marked as pointing only, and opens it', async () => {
    const h = harness();
    await open(h);
    openNew();
    type(en('antennaAlignment.satellite.id'), 'my-sat');
    type(en('antennaAlignment.satellite.name'), 'My satellite');
    type(en('antennaAlignment.satellite.formLongitude'), '-63.5');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.add') }));
    await settle();
    expect(h.save).toHaveBeenCalledWith(
      'antenna',
      expect.objectContaining({
        pointing: { satellites: [{ id: 'my-sat', name: 'My satellite', orbit: 'geostationary', longitudeDegrees: -63.5 }] },
      }),
      'r1',
    );
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment/satellite/my-sat');
    expect(screen.getByText(en('antennaAlignment.satellite.operator'))).toBeTruthy();
    // The tracked satellites follow the list.
    expect(h.getOrbital).toHaveBeenCalledTimes(2);
  });

  it('refuses an identifier a built-in satellite already has, before any request', async () => {
    const h = harness();
    await open(h);
    openNew();
    type(en('antennaAlignment.satellite.id'), 'silent-1');
    type(en('antennaAlignment.satellite.name'), 'Other');
    type(en('antennaAlignment.satellite.formLongitude'), '10');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.add') }));
    await settle();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getByText(en('antennaAlignment.satellite.problems.duplicateId'))).toBeTruthy();
  });

  it('needs the catalog number for another orbit', async () => {
    const h = harness();
    await open(h);
    openNew();
    type(en('antennaAlignment.satellite.id'), 'leo-1');
    type(en('antennaAlignment.satellite.name'), 'Leo');
    fireEvent.change(formScope().getByLabelText(en('antennaAlignment.satellite.orbit')), { target: { value: 'other' } });
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.add') }));
    await settle();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getByText(en('antennaAlignment.satellite.problems.required'))).toBeTruthy();
    type(en('antennaAlignment.satellite.formNorad'), '25544');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.add') }));
    await settle();
    expect(h.save).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('visibility-leo-1').textContent).toBe(en('antennaAlignment.satellite.unknownOrbit'));
  });

  it('refuses a seventeenth operator satellite before any request', async () => {
    const satellites = Array.from({ length: 16 }, (_, index) => ({ id: `s-${String(index)}`, name: `S ${String(index)}`, orbit: 'geostationary', longitudeDegrees: index }));
    const h = harness(stored({ satellites }));
    await open(h);
    openNew();
    type(en('antennaAlignment.satellite.id'), 'one-more');
    type(en('antennaAlignment.satellite.name'), 'One more');
    type(en('antennaAlignment.satellite.formLongitude'), '1');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.add') }));
    await settle();
    expect(h.save).not.toHaveBeenCalled();
    expect(formScope().getByText(en('antennaAlignment.satellite.problems.tooMany'))).toBeTruthy();
  });

  it('edits an operator satellite in its Settings section and removes it after a confirmation, which clears the target', async () => {
    const pointing = { target: 'my-sat', satellites: [{ id: 'my-sat', name: 'Mine', orbit: 'geostationary', longitudeDegrees: -63.5 }] };
    const h = harness(stored(pointing));
    await open(h, { path: '/antenna-alignment/satellite/my-sat' });
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.edit') }));
    await settle();
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment/satellite/my-sat/settings');
    // The identifier is a fact; the other fields are simple ones.
    expect(screen.queryByRole('textbox', { name: /^Identifier/u })).toBeNull();
    fireEvent.change(screen.getByRole('textbox', { name: /^Name/u }), { target: { value: 'Renamed' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    await settle();
    expect(h.save).toHaveBeenLastCalledWith(
      'antenna',
      expect.objectContaining({
        pointing: { target: 'my-sat', satellites: [{ id: 'my-sat', name: 'Renamed', orbit: 'geostationary', longitudeDegrees: -63.5 }] },
      }),
      'r1',
    );
    expect(screen.getByText('No unsaved changes')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.remove') }));
    const dialog = within(screen.getByRole('dialog'));
    expect(dialog.getByText(new RegExp(en('antennaAlignment.satellite.removeTarget'), 'u'))).toBeTruthy();
    expect(h.save).toHaveBeenCalledTimes(1);
    fireEvent.click(dialog.getByRole('button', { name: en('antennaAlignment.satellite.remove') }));
    await settle();
    expect(h.save).toHaveBeenLastCalledWith('antenna', expect.objectContaining({ pointing: {} }), 'r2');
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment/satellite');
    expect(screen.queryAllByText('Renamed')).toHaveLength(0);
  });

  it('checks the Settings of an operator satellite before any request and switches the field with the orbit', async () => {
    const pointing = { satellites: [{ id: 'my-sat', name: 'Mine', orbit: 'geostationary', longitudeDegrees: -63.5 }] };
    const h = harness(stored(pointing));
    await open(h, { path: '/antenna-alignment/satellite/my-sat/settings' });
    fireEvent.change(screen.getByRole('textbox', { name: /^Longitude/u }), { target: { value: '200' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getByText(en('antennaAlignment.satellite.problems.invalidLongitude'))).toBeTruthy();
    fireEvent.change(screen.getByRole('combobox', { name: /^Orbit/u }), { target: { value: 'other' } });
    expect(screen.queryByRole('textbox', { name: /^Longitude/u })).toBeNull();
    expect(screen.getByRole('textbox', { name: /^NORAD/u })).toBeTruthy();
  });

  it('puts the problems the server reports on the Settings fields', async () => {
    const refusal = new ApiClientError({
      kind: 'api',
      status: 400,
      code: 'config.invalid',
      errorClass: 'invalid_input',
      message: 'invalid',
      fields: [{ field: 'antenna.pointing.satellites.0.name', code: 'config.too_long', message: 'too long' }],
    });
    const pointing = { satellites: [{ id: 'my-sat', name: 'Mine', orbit: 'geostationary', longitudeDegrees: -63.5 }] };
    const h = harness(stored(pointing), refusal);
    await open(h, { path: '/antenna-alignment/satellite/my-sat/settings' });
    fireEvent.change(screen.getByRole('textbox', { name: /^Name/u }), { target: { value: 'Other' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    await settle();
    expect(h.save).toHaveBeenCalledTimes(1);
    expect(screen.getByText('1 unsaved change')).toBeTruthy();
    expect(screen.getByRole('textbox', { name: /^Name/u })).toHaveAttribute('aria-invalid', 'true');
  });

  it('shows a conflict with a reload', async () => {
    const conflict = new ApiClientError({ kind: 'api', status: 412, code: 'api.conflict', errorClass: 'conflict', message: 'stale' });
    const h = harness(stored(), conflict);
    await open(h, { path: '/antenna-alignment/satellite/example-geo-1' });
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.select') }));
    await settle();
    expect(screen.getByText(en('antennaAlignment.satellite.conflictTitle'))).toBeTruthy();
    // The Station tab reads the configuration too; the reload reads it once more.
    const before = h.load.mock.calls.length;
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.reload') }));
    await settle();
    expect(h.load.mock.calls.length).toBe(before + 1);
  });

  it('offers no change to a user without config.change and no delete of elements without satellites.manage', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['antenna.view', 'satellites.view'])}>
          <AlignmentInRoute services={h.api} satelliteServices={h.api} location={null} path="/antenna-alignment/satellite/leo-1" />
        </PermissionsProvider>
      </TestProviders>,
    );
    await settle();
    expect(screen.getAllByText('LEO One').length).toBeGreaterThan(0);
    for (const name of ['select', 'edit', 'remove', 'formTitleNew', 'deleteElements']) {
      expect(screen.queryByRole('button', { name: en(`antennaAlignment.satellite.${name}`) })).toBeNull();
    }
    expect(screen.queryByRole('tab', { name: en('antennaAlignment.satellite.section.settings') })).toBeNull();
    // The position needs no change: it stays.
    expect(screen.getByRole('button', { name: en('antennaAlignment.orbit.position.button') })).toBeTruthy();
  });
});

describe('the Orbital elements section (task 341)', () => {
  beforeEach(() => {
    window.localStorage.clear();
    installMatchMedia(false);
  });
  const KEY = 'antennaAlignment.orbit.';
  const positionButton = () => screen.getByRole<HTMLButtonElement>('button', { name: en(`${KEY}position.buttonLabel`, { name: 'LEO One' }) });

  it('shows the age next to the elements, the original text, and the satellite as a Warning for old ones', async () => {
    await open(harness(stored(LEO), saved(), LIST, overviewWith()), { path: '/antenna-alignment/satellite/leo-1/elements' });
    expect(screen.getByTestId('orbit-age-25544').textContent).toContain('10 days');
    expect(screen.getAllByText(en(`${KEY}elements.oldReason`, { days: 7 })).length).toBeGreaterThan(0);
    expect(screen.getAllByText('Warning').length).toBeGreaterThan(0);
    expect(screen.getByText(en(`${KEY}report.sourceUpload`))).toBeTruthy();
    expect(screen.getByText(en(`${KEY}elements.revPerDay`, { value: '1.00271' }))).toBeTruthy();
    const details = screen.getByText(en(`${KEY}elements.showRaw`)).closest('details');
    expect(details?.open).toBe(false);
    expect(within(details as HTMLElement).getByRole('region', { name: en(`${KEY}elements.raw`) }).textContent).toBe('raw tle');
  });

  it('calculates the position, with the typed UTC time, from the section and from the action', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    await open(h, { path: '/antenna-alignment/satellite/leo-1/elements' });
    fireEvent.click(positionButton());
    await settle();
    expect(h.getOrbitalPosition).toHaveBeenCalledWith(25544, undefined);
    expect(within(screen.getByTestId('orbit-position')).getByTestId('orbit-position-offset').textContent).toBe(
      en(`${KEY}position.after`, { age: '10 days' }),
    );
    const input = screen.getByLabelText(en(`${KEY}satellites.timeLabel`));
    fireEvent.change(input, { target: { value: '2026-11-19 12:00' } });
    expect(screen.getByText(en(`${KEY}satellites.timeInvalid`))).toBeTruthy();
    expect(positionButton().disabled).toBe(true);
    fireEvent.change(input, { target: { value: '2026-11-19T12:00:00Z' } });
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}position.button`) }));
    await settle();
    expect(h.getOrbitalPosition).toHaveBeenLastCalledWith(25544, '2026-11-19T12:00:00Z');
  });

  it('opens the section when the position is asked from the Overview', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    await open(h, { path: '/antenna-alignment/satellite/leo-1' });
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}position.button`) }));
    await settle();
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment/satellite/leo-1/elements');
    expect(screen.getByTestId('orbit-position')).toBeTruthy();
  });

  it('shows the error of the server by its code', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    h.getOrbitalPosition.mockRejectedValueOnce(
      new ApiClientError({ kind: 'api', status: 400, code: 'orbital.time_out_of_range', errorClass: 'invalid_input', message: 'x' }),
    );
    await open(h, { path: '/antenna-alignment/satellite/leo-1/elements' });
    fireEvent.click(positionButton());
    await settle();
    expect(screen.getByText(en(`${KEY}position.failedTitle`)).closest('.alert')?.textContent).toContain(en('errors.orbital.time_out_of_range'));
    expect(screen.queryByTestId('orbit-position')).toBeNull();
  });

  it('deletes the elements only after the confirmation, and reads the list again', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    await open(h, { path: '/antenna-alignment/satellite/leo-1/elements' });
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.deleteElements') }));
    const dialog = within(screen.getByRole('dialog'));
    expect(dialog.getByText(en(`${KEY}delete.text`, { name: 'LEO One', norad: '25544' }))).toBeTruthy();
    fireEvent.click(dialog.getByRole('button', { name: en('common.cancel') }));
    await settle();
    expect(h.deleteOrbital).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.deleteElements') }));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: en(`${KEY}delete.button`) }));
    await settle();
    expect(h.deleteOrbital).toHaveBeenCalledWith(25544);
    expect(h.getOrbital).toHaveBeenCalledTimes(2);
  });

  it('shows why the elements were not deleted, by code', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    h.deleteOrbital.mockRejectedValueOnce(new ApiClientError({ kind: 'api', status: 404, code: 'orbital.not_found', errorClass: 'not_found', message: 'x' }));
    await open(h, { path: '/antenna-alignment/satellite/leo-1/elements' });
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.deleteElements') }));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: en(`${KEY}delete.button`) }));
    await settle();
    expect(screen.getByText(en(`${KEY}delete.failedTitle`)).closest('.alert')?.textContent).toContain(en('errors.orbital.not_found'));
  });

  it('shows an unusable set as an Error with its reason and no position', async () => {
    const bad = { ...LEO_ELEMENTS, valid: false, problem: 'orbital.bad_checksum', epoch: null, ageSeconds: null, ageState: null };
    await open(harness(stored(LEO), saved(), LIST, overviewWith(bad)), { path: '/antenna-alignment/satellite/leo-1/elements' });
    expect(screen.getAllByText('Error').length).toBeGreaterThan(0);
    expect(screen.getByText(en(`${KEY}elements.invalidReason`, { reason: en('errors.orbital.bad_checksum') }))).toBeTruthy();
    expect(screen.queryByRole('button', { name: en(`${KEY}position.button`) })).toBeNull();
    expect(screen.getByRole('button', { name: en('antennaAlignment.satellite.deleteElements') })).toBeTruthy();
  });

  it('says plainly when a satellite has no elements or no NORAD number, and invents nothing', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith(null));
    const view = await open(h, { path: '/antenna-alignment/satellite/leo-1/elements' });
    expect(screen.getByText(new RegExp(en(`${KEY}satellites.noElements`), 'u'))).toBeTruthy();
    expect(screen.queryByRole('button', { name: en(`${KEY}position.button`) })).toBeNull();
    view.unmount();
    await open(harness(), { path: '/antenna-alignment/satellite/example-geo-1/elements' });
    expect(screen.getByText(en('antennaAlignment.satellite.elementsNoNorad'))).toBeTruthy();
  });

  it('shows the error of the orbital data with a retry inside the section, and the satellites all the same', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    h.getOrbital.mockRejectedValueOnce(new ApiClientError({ kind: 'api', status: 500, code: 'api.internal_error', errorClass: 'internal', message: 'x' }));
    await open(h, { path: '/antenna-alignment/satellite/leo-1/elements' });
    expect(screen.getAllByText('LEO One').length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole('button', { name: en('errorBlock.retry') }));
    await settle();
    expect(screen.getByTestId('orbit-age-25544')).toBeTruthy();
  });
});

describe.each(['list-detail', 'table-panel', 'item-page', 'levels'] as const)('the satellites in the %s style (task 341)', (style) => {
  beforeEach(() => {
    window.localStorage.clear();
    installMatchMedia(false);
  });

  it('lists the satellites with their states, opens one from the list and shows its elements at their address', async () => {
    const h = harness(stored({ target: 'silent-1', ...LEO }), saved(), LIST, overviewWith());
    const list = await open(h, { style });
    expect(document.querySelector(`[data-style="${style}"]`)).not.toBeNull();
    for (const name of ['Example Geostationary 1 (synthetic)', 'Silent Example (synthetic)', 'LEO One']) expect(screen.getAllByText(name).length).toBeGreaterThan(0);
    expect(screen.getAllByText('Stopped').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Warning').length).toBeGreaterThan(0);
    // The item is opened with the style's own control.
    const opener = screen.getAllByRole('button', { name: /LEO One/u }).find((button) => !button.hasAttribute('disabled'));
    fireEvent.click(opener as HTMLElement);
    await settle();
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment/satellite/leo-1');
    list.unmount();

    await open(h, { style, path: '/antenna-alignment/satellite/leo-1/elements' });
    expect(screen.getByTestId('orbit-age-25544')).toBeTruthy();
    expect(alignmentRouter.current?.state.location.pathname).toBe('/antenna-alignment/satellite/leo-1/elements');
  });

  it('saves the Settings of an operator satellite', async () => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    await open(h, { style, path: '/antenna-alignment/satellite/leo-1/settings' });
    if (style === 'levels') fireEvent.click(screen.getByRole('button', { name: /^Satellite/u }));
    fireEvent.change(screen.getByRole('textbox', { name: /^Name/u }), { target: { value: 'LEO Two' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    await settle();
    expect(h.save).toHaveBeenCalledWith(
      'antenna',
      expect.objectContaining({ pointing: { satellites: [{ id: 'leo-1', name: 'LEO Two', orbit: 'other', noradId: 25544 }] } }),
      'r1',
    );
  });
});

describe('languages and accessibility of the satellites', () => {
  beforeEach(() => {
    window.localStorage.clear();
    installMatchMedia(false);
  });

  it('is in Brazilian Portuguese with no missing text', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    await open(harness(stored(LEO), saved(), LIST, overviewWith()), { language: 'pt-BR', path: '/antenna-alignment/satellite/leo-1/elements' });
    expect(screen.getByText(pt('antennaAlignment.satellite.intro'))).toBeTruthy();
    expect(screen.getByTestId('satellite-status').textContent).toBe(pt('antennaAlignment.satellite.noTarget'));
    expect(screen.getAllByText(pt('antennaAlignment.satellite.section.elements')).length).toBeGreaterThan(0);
    expect(warn.mock.calls.filter((call) => String(call[0]).startsWith('Missing translation'))).toEqual([]);
    warn.mockRestore();
  });

  it('has the same satellite keys in both languages', () => {
    const keys = [...CATALOGS.en.keys()].filter((key) => key.startsWith('antennaAlignment.satellite.'));
    expect(keys.length).toBeGreaterThan(60);
    for (const key of keys) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
  });

  it.each([
    ['/antenna-alignment/satellite/example-geo-1', undefined],
    ['/antenna-alignment/satellite/leo-1/elements', 'pt-BR' as const],
    ['/antenna-alignment/satellite/leo-1/settings', undefined],
  ])('has no accessibility violation at %s in both themes', async (path, language) => {
    const h = harness(stored(LEO), saved(), LIST, overviewWith());
    await open(h, { path, language });
    if (path.endsWith('/elements')) {
      fireEvent.click(screen.getByRole('button', { name: (language === 'pt-BR' ? pt : en)('antennaAlignment.orbit.position.buttonLabel').replace('{name}', 'LEO One') }));
      await settle();
    }
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});
