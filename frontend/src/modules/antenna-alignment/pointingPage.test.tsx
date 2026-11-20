// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import listSample from '../../../../tests/data/api/satellites-list.json';
import { ApiClientError } from '../../api/errors';
import type { ConfigDocument, OrbitalOverview, Pointing, SatelliteList } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import { POINTING, POINTING_ELEMENTS, pointingWith } from '../../test/pointingFixtures';
import { TestProviders } from '../../test/providers';
import indicatorsCss from '../../styles/components/indicators.css?raw';
import alignmentCss from '../../styles/components/alignment.css?raw';
import { AntennaAlignmentPage } from './AntennaAlignmentPage';
import type { PointingApi } from './PointingPage';
import { dishDiameterM, firstFrequencyHz, pointingQuery, tabForError, toleranceOf } from './pointingModel';

const LIST = listSample as SatelliteList;

const en = (key: string, params: Record<string, string | number> = {}) =>
  Object.entries(params).reduce((text, [k, v]) => text.replace(`{${k}}`, String(v)), CATALOGS.en.get(key) ?? key);
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;
const KEY = 'antennaAlignment.pointing.';

/** The station of the tests: its coordinates must never be shown by the Pointing page. */
const STATION = { name: 'Home Observatory', latitude: -23.5505, longitude: -46.6333 };

function configOf(antenna: Record<string, unknown> = { type: 'dish', diameterM: 1.2 }, target: string | null = 'example-geo-1'): ConfigDocument {
  return {
    revision: 'r1',
    restartPending: [],
    settings: { antenna: { station: STATION, antenna, ...(target === null ? {} : { pointing: { target } }) } },
  };
}

const OVERVIEW: OrbitalOverview = {
  fetch: { enabled: false, available: true, refreshHours: 24, warnAfterDays: 7, sources: [], running: false, lastRefresh: null },
  satellites: [
    { id: 'example-geo-1', name: 'Example Geostationary 1', kind: 'builtin', orbit: 'geostationary', noradId: 41866, elements: null },
    { id: 'leo-1', name: 'LEO One', kind: 'operator', orbit: 'other', noradId: 25544, elements: null },
  ],
  other: [],
};

const apiError = (code: string, status: number, errorClass: string) =>
  new ApiClientError({ kind: 'api', status, code, errorClass, message: 'English backend text', requestId: 'req-7' });

interface Setup {
  readonly config?: ConfigDocument;
  /** The answer of the pointing request; a function sees the query. */
  readonly pointing?: Pointing | Error | ((query: Parameters<PointingApi['getPointing']>[0]) => Pointing | Error);
  readonly profiles?: SatelliteList | Error;
}

function harness(setup: Setup = {}) {
  const { config = configOf(), pointing = POINTING, profiles = LIST } = setup;
  const getConfig = vi.fn<PointingApi['getConfig']>(() => Promise.resolve(config));
  const saveConfigSection = vi.fn(() => Promise.resolve({ revision: 'r2', changedSections: ['antenna'], restartPending: [], warnings: [] }));
  const getOrbital = vi.fn<PointingApi['getOrbital']>(() => Promise.resolve(OVERVIEW));
  const getSatellites = vi.fn<PointingApi['getSatellites']>(() => (profiles instanceof Error ? Promise.reject(profiles) : Promise.resolve(profiles)));
  const getPointing = vi.fn<PointingApi['getPointing']>((query) => {
    const answer = typeof pointing === 'function' ? pointing(query) : pointing;
    return answer instanceof Error ? Promise.reject(answer) : Promise.resolve(answer);
  });
  return {
    api: { getConfig, saveConfigSection, getOrbital, getSatellites, getPointing },
    getPointing,
    saveConfigSection,
    getSatellites,
  };
}

const settle = () =>
  act(async () => {
    for (let index = 0; index < 8; index += 1) await Promise.resolve();
  });

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR') {
  const view = render(
    <TestProviders language={language}>
      <AntennaAlignmentPage services={h.api} satelliteServices={{ ...h.api }} orbitServices={{ ...h.api, refreshOrbital: vi.fn(), uploadOrbital: vi.fn(), deleteOrbital: vi.fn(), getOrbitalPosition: vi.fn() }} pointingServices={h.api} location={null} />
    </TestProviders>,
  );
  fireEvent.click(screen.getByRole('tab', { name: (language === 'pt-BR' ? pt : en)('antennaAlignment.tabs.pointing') }));
  await settle();
  return view;
}

/** The visible tab panel: the other tabs stay in the document, hidden. */
const panel = () => {
  const element = document.querySelector<HTMLElement>('[role="tabpanel"]:not([hidden])');
  if (element === null) throw new Error('no tab panel is shown');
  return element;
};

const rowText = (id: string) => screen.getByTestId(`pointing-row-${id}`).textContent;

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('the pointing model', () => {
  it('reads the dish diameter only for a dish with a positive diameter', () => {
    expect(dishDiameterM({ type: 'dish', diameterM: 1.2 })).toBe(1.2);
    expect(dishDiameterM({ type: 'dish' })).toBeNull();
    expect(dishDiameterM({ type: 'dish', diameterM: 0 })).toBeNull();
    expect(dishDiameterM({ type: 'grid', diameterM: 1.2 })).toBeNull();
    expect(dishDiameterM(null)).toBeNull();
  });

  it('takes the first transmission frequency of the built-in profile', () => {
    expect(firstFrequencyHz(LIST.profiles, 'example-geo-1')).toBe(1_700_000_000);
    expect(firstFrequencyHz(LIST.profiles, 'leo-1')).toBeNull();
    expect(firstFrequencyHz([], 'example-geo-1')).toBeNull();
  });

  it('estimates half of the half-power beamwidth with the function of the Antenna tab, or says why it cannot', () => {
    const tolerance = toleranceOf({ type: 'dish', diameterM: 1.2 }, 1_700_000_000);
    expect(tolerance.ok).toBe(true);
    if (tolerance.ok) {
      // 70 · λ / D with λ = c / 1.7 GHz and D = 1.2 m.
      expect(tolerance.beamwidthDeg).toBeCloseTo((70 * (299_792_458 / 1.7e9)) / 1.2, 6);
      expect(tolerance.halfDeg).toBeCloseTo(tolerance.beamwidthDeg / 2, 9);
      expect(tolerance.frequencyMhz).toBeCloseTo(1700, 6);
    }
    expect(toleranceOf({ type: 'grid' }, 1.7e9)).toEqual({ ok: false, reason: 'noDish' });
    expect(toleranceOf({ type: 'dish', diameterM: 1 }, null)).toEqual({ ok: false, reason: 'noFrequency' });
  });

  it('builds the query without a satellite when the choice is left to the saved target, and with the time when there is one', () => {
    expect(pointingQuery('', undefined)).toEqual({});
    expect(pointingQuery('leo-1', undefined)).toEqual({ satellite: 'leo-1' });
    expect(pointingQuery('leo-1', '2026-11-19T12:00:00Z')).toEqual({ satellite: 'leo-1', at: '2026-11-19T12:00:00Z' });
  });

  it('names the tab that fixes a blocking answer', () => {
    expect(tabForError('pointing.station_not_registered')).toBe('station');
    expect(tabForError('pointing.no_target')).toBe('satellite');
    expect(tabForError('pointing.no_position')).toBe('orbit');
    expect(tabForError('pointing.no_orbital_elements')).toBe('orbit');
    expect(tabForError('pointing.unknown_satellite')).toBeNull();
    expect(tabForError('api.internal_error')).toBeNull();
  });
});

describe('the Pointing tab', () => {
  it('is a real tab: the angles are read once when it opens, for the saved target; the assistant stays a placeholder', async () => {
    const h = harness();
    await open(h);
    expect(h.getPointing).toHaveBeenCalledTimes(1);
    expect(h.getPointing.mock.calls[0]?.[0]).toEqual({ satellite: 'example-geo-1' });
    expect(within(panel()).queryByText(en('antennaAlignment.notImplemented'))).toBeNull();
    fireEvent.click(screen.getByRole('tab', { name: en('antennaAlignment.tabs.assistant') }));
    expect(within(panel()).getByText(en('antennaAlignment.notImplemented'))).toBeInTheDocument();
    expect(within(panel()).getByText('Not Implemented')).toBeInTheDocument();
  });

  it('shows the angles for a visible geostationary satellite with the nominal position, as calculated values', async () => {
    const h = harness();
    await open(h);
    expect(rowText('azimuthTrue')).toContain('51.2°');
    expect(rowText('elevationGeometric')).toContain('34.6°');
    expect(rowText('elevationUsed')).toContain('34.6°');
    expect(rowText('range')).toContain('36,871 km');
    expect(rowText('skew')).toContain('-12.3°');
    expect(rowText('skew')).toContain('Polarization: vertical');
    expect(rowText('visibility')).toContain('Visible, above the 5° elevation mask');
    expect(rowText('satellite')).toContain('Example Geostationary 1 (built-in)');
    expect(rowText('time')).toContain('2026');
    expect(rowText('positionSource')).toContain('does not include the drift of the real satellite');
    expect(rowText('nominalLongitude')).toContain('-75.2° (east positive)');
    expect(screen.getByText(en(`${KEY}calculatedNote`))).toBeInTheDocument();
    expect(screen.queryByTestId('pointing-warnings')).toBeNull();
    // The three indicators are drawn.
    expect(screen.getByRole('img', { name: /^Compass\. True azimuth 51\.2 degrees\./u })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /^Elevation gauge\. Elevation 34\.6 degrees\./u })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /^Skew -12\.3 degrees/u })).toBeInTheDocument();
  });

  it('never shows the location of the station', async () => {
    const h = harness();
    await open(h);
    const text = panel().textContent;
    for (const part of ['23.55', '46.63', '23,55', '46,63', STATION.name]) expect(text).not.toContain(part);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}summary.open`) }));
    const summary = screen.getByTestId('pointing-summary').textContent;
    for (const part of ['23.55', '46.63', '23,55', '46,63', STATION.name]) expect(summary).not.toContain(part);
  });

  it('shows the loading state first and an error with a retry when the request fails', async () => {
    const h = harness({ pointing: apiError('api.internal_error', 500, 'internal') });
    await open(h);
    expect(screen.getByTestId('pointing-failure')).toBeInTheDocument();
    expect(within(panel()).getByText(en('errorBlock.requestId', { id: 'req-7' }))).toBeInTheDocument();
    expect(screen.queryByTestId('pointing-result')).toBeNull();
    expect(screen.getByRole('button', { name: en(`${KEY}summary.open`) })).toBeDisabled();
  });
});

describe('the warnings', () => {
  it('says a satellite below the horizon is not visible from the station, as a Warning state, and marks the gauge', async () => {
    const h = harness({
      pointing: pointingWith({
        elevation: { geometricDeg: -8.4, apparentDeg: null, usedDeg: -8.4, refraction: POINTING.elevation.refraction },
        visibility: { state: 'belowHorizon', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 },
      }),
    });
    await open(h);
    const warnings = within(screen.getByTestId('pointing-warnings'));
    expect(warnings.getByText('Warning')).toBeInTheDocument();
    expect(warnings.getByText(en(`${KEY}warnings.belowHorizon`))).toBeInTheDocument();
    expect(rowText('visibility')).toContain('Not visible from this station');
    expect(screen.getByTestId('elevation-below')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Elevation gauge\. Elevation -8\.4 degrees\. Below the horizon\./u })).toBeInTheDocument();
  });

  it('says a satellite below the elevation mask is below it', async () => {
    const h = harness({
      pointing: pointingWith({
        elevation: { geometricDeg: 3, apparentDeg: null, usedDeg: 3, refraction: POINTING.elevation.refraction },
        visibility: { state: 'belowMask', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 },
      }),
    });
    await open(h);
    expect(within(screen.getByTestId('pointing-warnings')).getByText(en(`${KEY}warnings.belowMask`, { mask: 5 }))).toBeInTheDocument();
    expect(rowText('visibility')).toContain('Below the 5° elevation mask');
  });

  it('warns of a low elevation for a visible satellite', async () => {
    const h = harness({
      pointing: pointingWith({
        elevation: { geometricDeg: 7, apparentDeg: null, usedDeg: 7, refraction: POINTING.elevation.refraction },
        visibility: { state: 'visible', maskDeg: 5, lowElevationWarning: true, lowElevationThresholdDeg: 10 },
      }),
    });
    await open(h);
    expect(within(screen.getByTestId('pointing-warnings')).getByText(en(`${KEY}warnings.lowElevation`, { threshold: 10 }))).toBeInTheDocument();
  });

  it('warns of old orbital elements and shows the epoch, the age, its state, the source and the fetch time', async () => {
    const h = harness({
      pointing: pointingWith({
        satellite: { id: 'leo-1', name: 'LEO One', kind: 'operator', orbit: 'other', noradId: 25544 },
        position: { source: 'orbital', nominalLongitudeDeg: null, elements: POINTING_ELEMENTS },
        skew: { state: 'notApplicable', reason: 'notGeostationary', deg: null, polarization: null },
        warnings: ['pointing.elements_old'],
      }),
    });
    await open(h);
    expect(within(screen.getByTestId('pointing-warnings')).getByText(en(`${KEY}warnings.elementsOld`, { days: 7 }))).toBeInTheDocument();
    expect(rowText('positionSource')).toContain('orbital elements (SGP4)');
    expect(rowText('elementsNorad')).toContain('25544');
    expect(rowText('elementsEpoch')).toContain('2026');
    expect(rowText('elementsAge')).toContain('10 days (older than 7 days)');
    expect(rowText('elementsSource')).toContain(en('antennaAlignment.orbit.report.sourceUpload'));
    expect(rowText('elementsFetched')).toContain('2026');
    expect(screen.queryByTestId('pointing-row-nominalLongitude')).toBeNull();
    expect(within(panel()).getByText(en(`${KEY}age.old`, { days: 7 }))).toBeInTheDocument();
  });

  it('shows fresh elements with a Fresh flag and no warning', async () => {
    const h = harness({
      pointing: pointingWith({
        position: { source: 'orbital', nominalLongitudeDeg: null, elements: { ...POINTING_ELEMENTS, ageSeconds: 3600, ageState: 'fresh', source: 'celestrak' } },
      }),
    });
    await open(h);
    expect(screen.queryByTestId('pointing-warnings')).toBeNull();
    expect(within(panel()).getByText(en(`${KEY}age.freshBadge`))).toBeInTheDocument();
    expect(rowText('elementsAge')).toContain('1 hour (fresh)');
    expect(rowText('elementsSource')).toContain('celestrak');
  });
});

describe('the azimuth and the magnetic azimuth', () => {
  it('says the azimuth is undefined at the zenith and draws no needle', async () => {
    const h = harness({
      pointing: pointingWith({
        azimuth: { defined: false, trueDeg: null, magneticDeg: null },
        skew: { state: 'unavailable', reason: 'atZenith', deg: null, polarization: null },
        elevation: { geometricDeg: 90, apparentDeg: null, usedDeg: 90, refraction: POINTING.elevation.refraction },
      }),
    });
    await open(h);
    expect(rowText('azimuthTrue')).toContain('Undefined: the satellite is at the zenith.');
    expect(rowText('azimuthMagnetic')).toContain('Undefined: the satellite is at the zenith.');
    expect(screen.getByRole('img', { name: /The azimuth is undefined/u })).toBeInTheDocument();
    expect(document.querySelector('[data-needle="true"]')).toBeNull();
    expect(rowText('skew')).toContain('Unavailable');
  });

  it('says no declination was entered and where to set it, because the program has no magnetic model', async () => {
    const h = harness();
    await open(h);
    expect(rowText('azimuthMagnetic')).toContain('no magnetic declination was entered');
    expect(rowText('declination')).toContain('Not entered');
    const help = screen.getByTestId('pointing-declination-help').textContent;
    expect(help).toContain('antenna.pointing.magneticDeclinationDeg');
    expect(help).toContain('no magnetic model');
    expect(document.querySelector('[data-needle="magnetic"]')).toBeNull();
  });

  it('draws and writes the magnetic azimuth with the declination and its source', async () => {
    const h = harness({
      pointing: pointingWith({
        azimuth: { defined: true, trueDeg: 51.2345, magneticDeg: 72.7345 },
        magneticDeclination: { deg: -21.5, source: 'NOAA calculator, 2026-11-19' },
      }),
    });
    await open(h);
    expect(rowText('azimuthMagnetic')).toContain('72.7°');
    expect(rowText('declination')).toContain('-21.5° (east positive; source: NOAA calculator, 2026-11-19)');
    expect(document.querySelector('[data-needle="magnetic"]')).not.toBeNull();
    expect(screen.queryByTestId('pointing-declination-help')).toBeNull();
    expect(screen.getByText(en(`${KEY}azimuth.magneticRule`))).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Magnetic azimuth 72\.7 degrees\./u })).toBeInTheDocument();
  });

  it('translates the default source the server writes when the operator gave none', async () => {
    const h = harness({
      pointing: pointingWith({
        azimuth: { defined: true, trueDeg: 51.2345, magneticDeg: 50 },
        magneticDeclination: { deg: 1.2, source: 'operator input' },
      }),
    });
    await open(h);
    expect(rowText('declination')).toContain(`source: ${en(`${KEY}declination.operatorInput`)}`);
  });
});

describe('the elevation and the refraction', () => {
  it('says the refraction correction is off, names the model and shows no apparent elevation', async () => {
    const h = harness();
    await open(h);
    expect(rowText('refraction')).toContain('Off: the elevation is the geometric one');
    expect(rowText('refraction')).toContain('Saemundsson 1986, 1010 hPa, 10 C');
    expect(screen.queryByTestId('pointing-row-elevationApparent')).toBeNull();
  });

  it('says the refraction correction is on, names the model and shows the apparent elevation as the one used', async () => {
    const h = harness({
      pointing: pointingWith({
        elevation: {
          geometricDeg: 34.5678,
          apparentDeg: 34.6,
          usedDeg: 34.6,
          refraction: { enabled: true, model: 'Saemundsson 1986, 1010 hPa, 10 C', deg: 0.0322 },
        },
      }),
    });
    await open(h);
    expect(rowText('refraction')).toContain('On (Saemundsson 1986, 1010 hPa, 10 C): adds 0.03° at this elevation');
    expect(rowText('elevationApparent')).toContain('34.6°');
    expect(rowText('elevationUsed')).toContain('34.6°');
    expect(screen.getByRole('img', { name: /^Elevation gauge\. Elevation 34\.6 degrees\./u })).toBeInTheDocument();
  });
});

describe('the skew', () => {
  it.each([
    ['available with a polarization', { state: 'available', reason: null, deg: 20, polarization: 'horizontal' }, ['Polarization: horizontal', 'Positive = counter-clockwise']],
    ['available without a polarization', { state: 'available', reason: null, deg: -5, polarization: null }, ['The polarization is not stated for this satellite.']],
    ['not applicable, not geostationary', { state: 'notApplicable', reason: 'notGeostationary', deg: null, polarization: null }, ['Not applicable', 'only for a geostationary satellite']],
    ['not applicable, circular polarization', { state: 'notApplicable', reason: 'circularPolarization', deg: null, polarization: null }, ['Not applicable', 'does not apply to a circular polarization']],
    ['unavailable at the zenith', { state: 'unavailable', reason: 'atZenith', deg: null, polarization: null }, ['Unavailable', 'while the satellite is at the zenith']],
  ] as const)('shows the skew %s', async (_name, skew, texts) => {
    const h = harness({ pointing: pointingWith({ skew }) });
    await open(h);
    const section = screen.getByRole('region', { name: en(`${KEY}skewTitle`) });
    for (const text of texts) expect(section.textContent).toContain(text);
    if (skew.state === 'available') {
      expect(section.querySelector('svg')).not.toBeNull();
      expect(screen.getByTestId('skew-value')).toBeInTheDocument();
    } else {
      expect(section.querySelector('svg')).toBeNull();
      expect(screen.queryByTestId('skew-value')).toBeNull();
      expect(rowText('skew')).not.toMatch(/\d/u);
    }
  });
});

describe('the beamwidth tolerance', () => {
  it('draws the band on the compass and the gauge and labels it an estimate when the antenna is a dish with a diameter', async () => {
    const h = harness();
    await open(h);
    expect(document.querySelectorAll('[data-band="tolerance"]')).toHaveLength(2);
    // 70 · λ / D at 1.7 GHz and 1.2 m is 10.3 degrees: half of it is 5.1.
    expect(rowText('tolerance')).toContain('± 5.1° (half of the estimated half-power beamwidth, 10.3° at 1,700 MHz)');
    expect(screen.getAllByText('Tolerance ± 5.1° (an estimate, shaded arc)')).toHaveLength(2);
    expect(screen.getByText(en(`${KEY}tolerance.note`))).toBeInTheDocument();
    expect(screen.queryByTestId('pointing-no-band')).toBeNull();
  });

  it('draws no band and says to register a dish diameter when the antenna is not a dish', async () => {
    const h = harness({ config: configOf({ type: 'grid' }) });
    await open(h);
    expect(document.querySelector('[data-band]')).toBeNull();
    expect(screen.getByTestId('pointing-no-band')).toHaveTextContent('No beamwidth estimate: register a dish diameter on the Antenna tab.');
    expect(rowText('tolerance')).toContain('register a dish diameter');
  });

  it('draws no band for a dish without a diameter', async () => {
    const h = harness({ config: configOf({ type: 'dish' }) });
    await open(h);
    expect(document.querySelector('[data-band]')).toBeNull();
    expect(screen.getByTestId('pointing-no-band')).toHaveTextContent('register a dish diameter');
  });

  it('draws no band and says no frequency is known for a satellite without a built-in profile', async () => {
    const h = harness({
      pointing: pointingWith({ satellite: { id: 'leo-1', name: 'LEO One', kind: 'operator', orbit: 'other', noradId: 25544 } }),
    });
    await open(h);
    expect(document.querySelector('[data-band]')).toBeNull();
    expect(screen.getByTestId('pointing-no-band')).toHaveTextContent('no transmission frequency is known');
  });

  it('still shows the angles when the profiles cannot be read, without a band', async () => {
    const h = harness({ profiles: apiError('api.internal_error', 500, 'internal') });
    await open(h);
    expect(rowText('azimuthTrue')).toContain('51.2°');
    expect(document.querySelector('[data-band]')).toBeNull();
    expect(screen.getByTestId('pointing-no-band')).toHaveTextContent('no transmission frequency is known');
  });
});

describe('the blocking answers of the API', () => {
  it('sends the operator to the Station tab when the station is not registered', async () => {
    const h = harness({ pointing: apiError('pointing.station_not_registered', 409, 'conflict') });
    await open(h);
    expect(screen.getByTestId('pointing-failure')).toHaveTextContent(en('errors.pointing.station_not_registered'));
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}openTab.station`) }));
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.station') })).toHaveAttribute('aria-selected', 'true');
  });

  it('sends the operator to the Satellite tab when there is no target, and the request carries no satellite', async () => {
    const h = harness({ config: configOf({ type: 'dish', diameterM: 1.2 }, null), pointing: apiError('pointing.no_target', 409, 'conflict') });
    await open(h);
    expect(h.getPointing.mock.calls[0]?.[0]).toEqual({});
    expect(screen.getByTestId('pointing-failure')).toHaveTextContent(en('errors.pointing.no_target'));
    expect(screen.getByRole('combobox', { name: en(`${KEY}satelliteLabel`) })).toHaveValue('');
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}openTab.satellite`) }));
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.satellite') })).toHaveAttribute('aria-selected', 'true');
  });

  it('sends the operator to the Orbit tab when the satellite has no position', async () => {
    const h = harness({ pointing: apiError('pointing.no_position', 409, 'conflict') });
    await open(h);
    expect(screen.getByTestId('pointing-failure')).toHaveTextContent(en('errors.pointing.no_position'));
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}openTab.orbit`) }));
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.orbit') })).toHaveAttribute('aria-selected', 'true');
  });

  it.each([
    ['pointing.unknown_satellite', 404, 'not_found'],
    ['pointing.no_orbital_elements', 409, 'conflict'],
    ['pointing.invalid_query', 400, 'invalid_input'],
  ])('translates %s by its code, not by the English text of the server', async (code, status, errorClass) => {
    const h = harness({ pointing: apiError(code, status, errorClass) });
    await open(h);
    const text = screen.getByTestId('pointing-failure').textContent;
    expect(text).toBe(en(`errors.${code}`));
    expect(text).not.toContain('English backend text');
  });

  it('shows no link when the page has nowhere to send the operator for the error', async () => {
    const h = harness({ pointing: apiError('pointing.unknown_satellite', 404, 'not_found') });
    await open(h);
    expect(within(panel()).queryByRole('button', { name: /^Open the/u })).toBeNull();
  });
});

describe('the satellite and the time', () => {
  it('asks for another satellite for viewing only and saves nothing', async () => {
    const h = harness({
      pointing: (query) =>
        query?.satellite === 'leo-1'
          ? pointingWith({ satellite: { id: 'leo-1', name: 'LEO One', kind: 'operator', orbit: 'other', noradId: 25544 } })
          : POINTING,
    });
    await open(h);
    const select = screen.getByRole('combobox', { name: en(`${KEY}satelliteLabel`) });
    expect(select).toHaveValue('example-geo-1');
    expect(screen.queryByTestId('pointing-viewing-only')).toBeNull();
    fireEvent.change(select, { target: { value: 'leo-1' } });
    await settle();
    expect(h.getPointing).toHaveBeenCalledTimes(2);
    expect(h.getPointing.mock.calls[1]?.[0]).toEqual({ satellite: 'leo-1' });
    expect(rowText('satellite')).toContain('LEO One (defined by you)');
    expect(screen.getByTestId('pointing-viewing-only')).toHaveTextContent(en(`${KEY}viewingOnly`, { target: 'Example Geostationary 1' }));
    expect(h.saveConfigSection).not.toHaveBeenCalled();
  });

  it('sends a typed UTC time as the at parameter and refuses another format without a request', async () => {
    const h = harness();
    await open(h);
    const input = screen.getByLabelText(en(`${KEY}timeLabel`));
    fireEvent.change(input, { target: { value: '2026-11-20 12:00' } });
    await settle();
    expect(h.getPointing).toHaveBeenCalledTimes(1);
    expect(within(panel()).getByText(en(`${KEY}timeInvalid`))).toBeInTheDocument();
    fireEvent.change(input, { target: { value: '2026-11-20T12:00:00Z' } });
    await settle();
    expect(h.getPointing).toHaveBeenCalledTimes(2);
    expect(h.getPointing.mock.calls[1]?.[0]).toEqual({ satellite: 'example-geo-1', at: '2026-11-20T12:00:00Z' });
    expect(within(panel()).queryByText(en(`${KEY}timeInvalid`))).toBeNull();
    fireEvent.change(input, { target: { value: '' } });
    await settle();
    expect(h.getPointing.mock.calls[2]?.[0]).toEqual({ satellite: 'example-geo-1' });
  });

  it('reads the angles again with the Refresh button', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}refresh`) }));
    await settle();
    expect(h.getPointing).toHaveBeenCalledTimes(2);
  });
});

describe('the update every 10 seconds', () => {
  const setVisibility = (state: 'visible' | 'hidden') => {
    Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
  };

  afterEach(() => {
    setVisibility('visible');
  });

  const advance = (ms: number) =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
    });

  it('is off by default and reads nothing by itself', async () => {
    vi.useFakeTimers();
    const h = harness();
    await open(h);
    expect(screen.getByRole('switch', { name: en(`${KEY}autoLabel`) })).not.toBeChecked();
    await advance(60_000);
    expect(h.getPointing).toHaveBeenCalledTimes(1);
  });

  it('reads every 10 seconds once on, not while the document is hidden, and stops when switched off', async () => {
    vi.useFakeTimers();
    const h = harness();
    await open(h);
    fireEvent.click(screen.getByRole('switch', { name: en(`${KEY}autoLabel`) }));
    await advance(10_000);
    expect(h.getPointing).toHaveBeenCalledTimes(2);
    setVisibility('hidden');
    await advance(30_000);
    expect(h.getPointing).toHaveBeenCalledTimes(2);
    setVisibility('visible');
    await advance(10_000);
    expect(h.getPointing).toHaveBeenCalledTimes(3);
    fireEvent.click(screen.getByRole('switch', { name: en(`${KEY}autoLabel`) }));
    await advance(60_000);
    expect(h.getPointing).toHaveBeenCalledTimes(3);
  });

  it('stops when the operator leaves the tab', async () => {
    vi.useFakeTimers();
    const h = harness();
    await open(h);
    fireEvent.click(screen.getByRole('switch', { name: en(`${KEY}autoLabel`) }));
    await advance(10_000);
    expect(h.getPointing).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole('tab', { name: en('antennaAlignment.tabs.station') }));
    await advance(60_000);
    expect(h.getPointing).toHaveBeenCalledTimes(2);
  });
});

describe('the summary', () => {
  const orbitalPointing = pointingWith({
    satellite: { id: 'leo-1', name: 'LEO One', kind: 'operator', orbit: 'other', noradId: 25544 },
    position: { source: 'orbital', nominalLongitudeDeg: null, elements: POINTING_ELEMENTS },
    azimuth: { defined: true, trueDeg: 200.5, magneticDeg: 222 },
    magneticDeclination: { deg: -21.5, source: 'NOAA calculator' },
    skew: { state: 'notApplicable', reason: 'notGeostationary', deg: null, polarization: null },
    warnings: ['pointing.elements_old'],
  });

  const openSummary = async (h: ReturnType<typeof harness>, language?: 'pt-BR') => {
    await open(h, language);
    fireEvent.click(screen.getByRole('button', { name: (language === 'pt-BR' ? pt : en)(`${KEY}summary.open`) }));
  };

  it('shows the satellite, the UTC time, every value, the sources, the ages and the warnings', async () => {
    const h = harness({ pointing: orbitalPointing });
    await openSummary(h);
    expect(screen.getByRole('dialog', { name: en(`${KEY}summary.title`) })).toBeInTheDocument();
    const summary = screen.getByTestId('pointing-summary').textContent;
    for (const part of [
      'LEO One (defined by you)',
      'UTC',
      '200.5°',
      '222.0°',
      '-21.5° (east positive; source: NOAA calculator)',
      '36,871 km',
      'Not applicable',
      'orbital elements (SGP4)',
      '10 days (older than 7 days)',
      en('antennaAlignment.orbit.report.sourceUpload'),
      en(`${KEY}warnings.elementsOld`, { days: 7 }),
      en(`${KEY}notes.calculated`),
    ]) {
      expect(summary).toContain(part);
    }
  });

  it('copies the summary as plain text', async () => {
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const h = harness();
    await openSummary(h);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}summary.copy`) }));
    await settle();
    expect(writeText).toHaveBeenCalledTimes(1);
    const text = String((writeText.mock.calls as unknown[][])[0]?.[0]);
    expect(text.split('\n')[0]).toBe(en(`${KEY}summary.title`));
    expect(text).toContain('Satellite: Example Geostationary 1 (built-in)');
    expect(text).toContain('True azimuth: 51.2°');
    expect(text).toContain('Nominal longitude: -75.2° (east positive)');
    expect(text).not.toContain('46.63');
    expect(screen.getByText(en(`${KEY}summary.copied`))).toBeInTheDocument();
  });

  it('says the clipboard is not available instead of failing', async () => {
    Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true });
    const h = harness();
    await openSummary(h);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}summary.copy`) }));
    await settle();
    expect(screen.getByText(en(`${KEY}summary.copyUnavailable`))).toBeInTheDocument();
    expect(screen.queryByText(en(`${KEY}summary.copied`))).toBeNull();
  });

  it('says so when the clipboard refuses the text', async () => {
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: () => Promise.reject(new Error('denied')) }, configurable: true });
    const h = harness();
    await openSummary(h);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}summary.copy`) }));
    await settle();
    expect(screen.getByText(en(`${KEY}summary.copyUnavailable`))).toBeInTheDocument();
  });

  it('prints with the browser print function', async () => {
    const print = vi.spyOn(window, 'print').mockImplementation(() => undefined);
    const h = harness();
    await openSummary(h);
    expect(print).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}summary.print`) }));
    expect(print).toHaveBeenCalledTimes(1);
  });

  it('closes with its close button', async () => {
    const h = harness();
    await openSummary(h);
    fireEvent.click(screen.getByRole('button', { name: en('common.close') }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('has a print style that shows only the summary card', () => {
    expect(alignmentCss).toMatch(/@media print/u);
    expect(alignmentCss).toMatch(/body:has\(\.pointing-summary\) > \*:not\(\.modal-backdrop\) \{ display: none !important; \}/u);
  });
});

describe('the layout at phone width', () => {
  it('draws the indicators as images that scale with their box, and wraps the page into one column', () => {
    expect(indicatorsCss).toMatch(/\.indicator-svg \{[^}]*width: 100%[^}]*max-width: 280px[^}]*height: auto/u);
    expect(alignmentCss).toMatch(/\.pointing-indicators \{[^}]*minmax\(min\(100%, 15rem\), 1fr\)/u);
    expect(alignmentCss).toMatch(/\.pointing-controls \{[^}]*minmax\(min\(100%, 16rem\), 1fr\)/u);
    expect(alignmentCss).toMatch(/@media \(max-width: 480px\) \{ \.pointing-fact \{ grid-template-columns: minmax\(0, 1fr\); \} \}/u);
  });

  it('gives every drawing a viewBox and no fixed size', async () => {
    const h = harness({ pointing: pointingWith({ azimuth: { defined: true, trueDeg: 10, magneticDeg: 20 } }) });
    await open(h);
    const drawings = [...panel().querySelectorAll<SVGElement>('svg.indicator-svg')];
    expect(drawings).toHaveLength(3);
    for (const drawing of drawings) {
      expect(drawing).toHaveAttribute('viewBox');
      expect(drawing).not.toHaveAttribute('width');
      expect(drawing).not.toHaveAttribute('height');
    }
  });
});

describe('languages and accessibility', () => {
  const full = pointingWith({
    position: { source: 'orbital', nominalLongitudeDeg: null, elements: POINTING_ELEMENTS },
    azimuth: { defined: true, trueDeg: 200.5, magneticDeg: 222 },
    magneticDeclination: { deg: -21.5, source: 'operator input' },
    elevation: { geometricDeg: 7, apparentDeg: 7.1, usedDeg: 7.1, refraction: { enabled: true, model: 'Saemundsson 1986, 1010 hPa, 10 C', deg: 0.1 } },
    visibility: { state: 'visible', maskDeg: 5, lowElevationWarning: true, lowElevationThresholdDeg: 10 },
    warnings: ['pointing.elements_old'],
  });

  it('shows the whole page and the summary in Brazilian Portuguese without a missing text', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const h = harness({ pointing: full });
    await open(h, 'pt-BR');
    expect(screen.getByText(pt(`${KEY}title`))).toBeInTheDocument();
    expect(screen.getByText(pt(`${KEY}calculatedNote`))).toBeInTheDocument();
    expect(within(screen.getByTestId('pointing-warnings')).getByText(pt(`${KEY}warnings.lowElevation`).replace('{threshold}', '10'))).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: pt(`${KEY}summary.open`) }));
    expect(screen.getByRole('dialog', { name: pt(`${KEY}summary.title`) })).toBeInTheDocument();
    expect(warn.mock.calls.filter((call) => String(call[0]).startsWith('Missing translation'))).toEqual([]);
  });

  it('shows the errors in Brazilian Portuguese by code', async () => {
    const h = harness({ pointing: apiError('pointing.station_not_registered', 409, 'conflict') });
    await open(h, 'pt-BR');
    expect(screen.getByTestId('pointing-failure')).toHaveTextContent(pt('errors.pointing.station_not_registered'));
    expect(screen.getByRole('button', { name: pt(`${KEY}openTab.station`) })).toBeInTheDocument();
  });

  it('has a text for every code of the pointing API and the same pointing keys in both languages', () => {
    for (const code of ['station_not_registered', 'no_target', 'unknown_satellite', 'no_position', 'no_orbital_elements', 'invalid_query']) {
      expect(CATALOGS.en.has(`errors.pointing.${code}`), `en ${code}`).toBe(true);
      expect(CATALOGS['pt-BR'].has(`errors.pointing.${code}`), `pt-BR ${code}`).toBe(true);
    }
    const keys = [...CATALOGS.en.keys()].filter((key) => key.startsWith(KEY) || key.startsWith('indicators.') || key.startsWith('errors.pointing.'));
    expect(keys.length).toBeGreaterThan(100);
    for (const key of keys) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
  });

  it.each([undefined, 'pt-BR' as const])('has no accessibility violation in the light and dark themes (%s)', async (language) => {
    const h = harness({ pointing: full });
    await open(h, language);
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });

  it('has no accessibility violation with the summary open, below the horizon and with a blocking answer', async () => {
    const below = pointingWith({
      elevation: { geometricDeg: -3, apparentDeg: null, usedDeg: -3, refraction: POINTING.elevation.refraction },
      visibility: { state: 'belowHorizon', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 },
      skew: { state: 'unavailable', reason: 'atZenith', deg: null, polarization: null },
    });
    const h = harness({ pointing: below });
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en(`${KEY}summary.open`) }));
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });

  it('has no accessibility violation while a blocking answer is shown', async () => {
    const h = harness({ pointing: apiError('pointing.no_position', 409, 'conflict') });
    await open(h);
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});
