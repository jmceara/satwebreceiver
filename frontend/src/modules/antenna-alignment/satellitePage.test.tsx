// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import listSample from '../../../../tests/data/api/satellites-list.json';
import { ApiClientError } from '../../api/errors';
import { isSatelliteProfileView } from '../../api/guards';
import type { ConfigDocument, ConfigSaved, SatelliteList } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { TestProviders } from '../../test/providers';
import { accessibilityViolations } from '../../test/axe';
import { AntennaAlignmentPage } from './AntennaAlignmentPage';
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

function harness(initial: ConfigDocument = stored(), outcome: ConfigSaved | Error = saved(), list: SatelliteList = LIST) {
  const load = vi.fn<SatelliteApi['getConfig']>(() => Promise.resolve(initial));
  const save = vi.fn<SatelliteApi['saveConfigSection']>(() =>
    outcome instanceof Error ? Promise.reject(outcome) : Promise.resolve(outcome),
  );
  const satellites = vi.fn<SatelliteApi['getSatellites']>(() => Promise.resolve(list));
  return { api: { getConfig: load, saveConfigSection: save, getSatellites: satellites } satisfies SatelliteApi, load, save, satellites };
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

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <AntennaAlignmentPage services={h.api} satelliteServices={h.api} location={null} />
    </TestProviders>,
  );
  fireEvent.click(screen.getByRole('tab', { name: (language === 'pt-BR' ? pt : en)('antennaAlignment.tabs.satellite') }));
  await settle();
}

/** The form of an operator satellite: the Station tab is mounted too and has fields with the same labels. */
/** The satellite dialog (task 297, ADR-035). */
const formScope = () => within(screen.getByRole('dialog'));

/** Opens the dialog of a new satellite. */
const openNew = () => {
  fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.formTitleNew') }));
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

describe('the Satellite page', () => {
  it('lists built-in satellites with their verified data and says nothing is selected', async () => {
    await open(harness());
    expect(screen.getByTestId('satellite-status').textContent).toBe(en('antennaAlignment.satellite.noTarget'));
    const card = screen.getByTestId('satellite-example-geo-1');
    expect(within(card).getByText(en('antennaAlignment.satellite.builtin'))).toBeTruthy();
    expect(within(card).getByText(/Synthetic test data/u)).toBeTruthy();
    expect(screen.getByTestId('visibility-example-geo-1').textContent).toContain('48°');
  });

  it('selects a satellite by saving the target and keeps the station and the antenna as stored', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.selectLabel', { name: 'Example Geostationary 1 (synthetic)' }) }));
    await settle();
    expect(h.save).toHaveBeenCalledWith(
      'antenna',
      { station: STATION, antenna: { type: 'dish' }, pointing: { target: 'example-geo-1' } },
      'r1',
    );
    expect(screen.getByTestId('satellite-status').textContent).toContain('Example Geostationary 1');
    expect(screen.getByText(en('antennaAlignment.satellite.selected'))).toBeTruthy();
  });

  it('warns when the selected satellite is not transmitting', async () => {
    await open(harness(stored({ target: 'silent-1' })));
    expect(screen.getByText(en('antennaAlignment.satellite.notTransmittingTitle'))).toBeTruthy();
  });

  it('flags a selected satellite below the horizon', async () => {
    const pointing = { target: 'far', satellites: [{ id: 'far', name: 'Far side', orbit: 'geostationary', longitudeDegrees: 100 }] };
    await open(harness(stored(pointing)));
    expect(screen.getByText(en('antennaAlignment.satellite.belowAlertTitle'))).toBeTruthy();
    expect(screen.getByTestId('visibility-far').textContent).toContain(en('antennaAlignment.satellite.belowHorizon', { value: '' }).slice(0, 20));
  });

  it('does not calculate the visibility without a registered station', async () => {
    await open(harness(stored(undefined, null)));
    expect(screen.getByText(en('antennaAlignment.satellite.stationHint'))).toBeTruthy();
    expect(screen.getByTestId('visibility-example-geo-1').textContent).toBe(en('antennaAlignment.satellite.unknownNoStation'));
  });

  it('reports a selected satellite that is no longer listed', async () => {
    await open(harness(stored({ target: 'gone' })));
    expect(screen.getByTestId('satellite-status').textContent).toBe(en('antennaAlignment.satellite.staleTarget', { id: 'gone' }));
  });

  it('adds an operator satellite, marked as pointing only', async () => {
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
    const card = screen.getByTestId('satellite-my-sat');
    expect(within(card).getByText(en('antennaAlignment.satellite.operator'))).toBeTruthy();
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

  it('edits and removes an operator satellite, and removing the selected one clears the target', async () => {
    const pointing = { target: 'my-sat', satellites: [{ id: 'my-sat', name: 'Mine', orbit: 'geostationary', longitudeDegrees: -63.5 }] };
    const h = harness(stored(pointing));
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.editLabel', { name: 'Mine' }) }));
    type(en('antennaAlignment.satellite.name'), 'Renamed');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.update') }));
    await settle();
    expect(h.save).toHaveBeenLastCalledWith(
      'antenna',
      expect.objectContaining({
        pointing: { target: 'my-sat', satellites: [{ id: 'my-sat', name: 'Renamed', orbit: 'geostationary', longitudeDegrees: -63.5 }] },
      }),
      'r1',
    );
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.removeLabel', { name: 'Renamed' }) }));
    await settle();
    expect(h.save).toHaveBeenLastCalledWith('antenna', expect.objectContaining({ pointing: {} }), 'r2');
    expect(screen.queryByTestId('satellite-my-sat')).toBeNull();
  });

  it('shows a conflict and the problems the server reports', async () => {
    const conflict = new ApiClientError({ kind: 'api', status: 412, code: 'api.conflict', errorClass: 'conflict', message: 'stale' });
    const h = harness(stored(), conflict);
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.satellite.selectLabel', { name: 'Example Geostationary 1 (synthetic)' }) }));
    await settle();
    expect(screen.getByText(en('antennaAlignment.satellite.conflictTitle'))).toBeTruthy();
  });

  it('is in Brazilian Portuguese and accessible in both themes', async () => {
    const h = harness();
    await open(h, 'pt-BR');
    expect(screen.getByText(pt('antennaAlignment.satellite.title'))).toBeTruthy();
    expect(screen.getByTestId('satellite-status').textContent).toBe(pt('antennaAlignment.satellite.noTarget'));
    // The loaded page itself (not a second copy of it) is checked in both themes.
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});
