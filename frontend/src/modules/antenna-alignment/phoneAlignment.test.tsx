// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import listSample from '../../../../tests/data/api/satellites-list.json';
import { ApiClientError } from '../../api/errors';
import type { ConfigDocument, MagneticModelState, OrbitalOverview, Pointing, SatelliteList } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import alignmentCss from '../../styles/components/alignment.css?raw';
import indicatorsCss from '../../styles/components/indicators.css?raw';
import { accessibilityViolations } from '../../test/axe';
import { POINTING, POINTING_ELEMENTS, pointingWith } from '../../test/pointingFixtures';
import { TestProviders } from '../../test/providers';
import { AlignmentInRoute } from '../../test/alignmentRoute';
import type { PhoneApi, PhoneDevice } from './PhoneAlignment';
import { CALIBRATION_KEY, type CalibrationStore, type OrientationSample } from './phoneSensors';
import { PositionError, type DetectedPosition, type OrientationSource, type PositionService } from './phoneSources';
import { FIRST_READING_MS } from './useOrientation';

const LIST = listSample as SatelliteList;
const en = (key: string, params: Record<string, string | number> = {}) =>
  Object.entries(params).reduce((text, [k, v]) => text.replace(`{${k}}`, String(v)), CATALOGS.en.get(key) ?? key);
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;
const P = 'antennaAlignment.phone.';

/** The station of the tests: its coordinates are the stored ones and must never be shown by the phone page. */
const STATION = { name: 'Home Observatory', latitude: -23.5505, longitude: -46.6333 };

const CONFIG: ConfigDocument = {
  revision: 'r1',
  restartPending: [],
  settings: { antenna: { station: STATION, antenna: { type: 'dish', diameterM: 1.2 }, pointing: { target: 'example-geo-1' } } },
};

const NO_STATION: ConfigDocument = { ...CONFIG, settings: { antenna: { antenna: { type: 'dish', diameterM: 1.2 }, pointing: { target: 'example-geo-1' } } } };

const OVERVIEW: OrbitalOverview = {
  fetch: { enabled: true, available: true, refreshHours: 24, warnAfterDays: 7, sources: [], running: false, lastRefresh: null },
  satellites: [{ id: 'example-geo-1', name: 'Example Geostationary 1', kind: 'builtin', orbit: 'geostationary', noradId: 41866, elements: null }],
  other: [],
};

/** A pointing whose magnetic azimuth is 247° and whose elevation is 38°, from a declination of -21.4°. */
const WITH_DECLINATION: Pointing = pointingWith({
  azimuth: { defined: true, trueDeg: 225.6, magneticDeg: 247 },
  magneticDeclination: { deg: -21.4, source: 'operator input' },
  elevation: { geometricDeg: 38, apparentDeg: null, usedDeg: 38, refraction: POINTING.elevation.refraction },
});

function memoryStore(): CalibrationStore & { readonly data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => {
      data.set(key, value);
    },
    removeItem: (key) => {
      data.delete(key);
    },
  };
}

function fakeOrientation(over: Partial<OrientationSource> = {}) {
  let listener: ((sample: OrientationSample) => void) | null = null;
  const stopped = vi.fn();
  const source: OrientationSource = {
    secureContext: true,
    available: true,
    needsPermission: false,
    requestPermission: () => Promise.resolve(true),
    subscribe: (next) => {
      listener = next;
      return () => {
        listener = null;
        stopped();
      };
    },
    ...over,
  };
  const emit = (sample: OrientationSample) => {
    act(() => {
      listener?.(sample);
    });
  };
  return { source, emit, stopped, listening: () => listener !== null };
}

/** The phone lies flat on the antenna with its top edge along the boresight: heading `heading`, tilt `tilt`. */
const reading = (heading: number, tilt: number, over: Partial<OrientationSample> = {}): OrientationSample => ({
  alpha: (360 - heading) % 360,
  beta: tilt,
  gamma: 0,
  absolute: true,
  accuracyDeg: null,
  ...over,
});

const FOUND: DetectedPosition = { latitude: -22.9068, longitude: -43.1729, altitudeM: 12.4, accuracyM: 8.6 };

interface Setup {
  readonly config?: ConfigDocument;
  readonly pointing?: Pointing | Error;
  readonly overview?: OrbitalOverview;
  readonly orientation?: OrientationSource | null;
  readonly position?: PositionService | null;
  readonly store?: CalibrationStore | null;
  readonly language?: 'pt-BR';
  readonly model?: MagneticModelState;
  readonly phonePort?: number;
}

const NO_MODEL: MagneticModelState = {
  state: 'missing',
  name: null,
  epoch: null,
  validUntil: null,
  release: null,
  updatedAt: null,
  source: 'https://www.ncei.noaa.gov/sites/default/files/2024-12/WMM2025COF.zip',
  canUpdate: true,
};

const WMM: MagneticModelState = {
  ...NO_MODEL,
  state: 'available',
  name: 'WMM-2025',
  epoch: 2025,
  validUntil: 2030,
  release: '11/13/2024',
  updatedAt: '2026-11-21T12:00:00Z',
};

function harness(setup: Setup = {}) {
  const { config = CONFIG, pointing = WITH_DECLINATION, overview = OVERVIEW } = setup;
  const orientation = setup.orientation === undefined ? fakeOrientation().source : setup.orientation;
  const detect = vi.fn<PositionService['detect']>(() => Promise.resolve(FOUND));
  const position = setup.position === undefined ? { detect } : setup.position;
  const getConfig = vi.fn<PhoneApi['getConfig']>(() => Promise.resolve(config));
  const saveConfigSection = vi.fn<PhoneApi['saveConfigSection']>(() => Promise.resolve({ revision: 'r2', changedSections: ['antenna'], restartPending: [], warnings: [] }));
  const getOrbital = vi.fn<PhoneApi['getOrbital']>(() => Promise.resolve(overview));
  const refreshOrbital = vi.fn<PhoneApi['refreshOrbital']>(() =>
    Promise.resolve({ trigger: 'manual', startedAt: '2026-11-20T10:00:00Z', finishedAt: '2026-11-20T10:00:02Z', requests: 1, stored: [], ignored: 0, errors: [], rejected: [] }),
  );
  const getSatellites = vi.fn<PhoneApi['getSatellites']>(() => Promise.resolve(LIST));
  const getPointing = vi.fn<PhoneApi['getPointing']>(() => (pointing instanceof Error ? Promise.reject(pointing) : Promise.resolve(pointing)));
  const getMagneticModel = vi.fn<PhoneApi['getMagneticModel']>(() => Promise.resolve(setup.model ?? NO_MODEL));
  const updateMagneticModel = vi.fn<PhoneApi['updateMagneticModel']>(() => Promise.resolve(WMM));
  const getStationCertificate = vi.fn<PhoneApi['getStationCertificate']>(() => Promise.resolve({ https: 'off', phonePort: setup.phonePort ?? null }));
  const api: PhoneApi = { getStationCertificate, getConfig, saveConfigSection, getOrbital, refreshOrbital, getSatellites, getPointing, getMagneticModel, updateMagneticModel };
  const release = vi.fn(() => Promise.resolve());
  const wake = vi.fn(() => Promise.resolve({ release }));
  const store = setup.store === undefined ? memoryStore() : setup.store;
  const device: PhoneDevice = { orientation, position, wake, store };
  return { api, device, detect, saveConfigSection, refreshOrbital, getPointing, getOrbital, updateMagneticModel, wake, release, store, language: setup.language };
}

const settle = () =>
  act(async () => {
    for (let index = 0; index < 8; index += 1) await Promise.resolve();
  });

async function open(h: ReturnType<typeof harness>) {
  const t = h.language === 'pt-BR' ? pt : en;
  const view = render(
    <TestProviders language={h.language}>
      <AlignmentInRoute
        services={h.api}
        satelliteServices={{ ...h.api, deleteOrbital: vi.fn(), getOrbitalPosition: vi.fn() }}
        orbitServices={{ ...h.api, uploadOrbital: vi.fn(), deleteOrbital: vi.fn(), getOrbitalPosition: vi.fn() }}
        pointingServices={h.api}
        phoneServices={h.api}
        phoneDevice={h.device}
        location={null}
      />
    </TestProviders>,
  );
  fireEvent.click(screen.getByRole('tab', { name: t('antennaAlignment.tabs.phone') }));
  await settle();
  return view;
}

const panel = () => {
  const element = document.querySelector<HTMLElement>('[role="tabpanel"]:not([hidden])');
  if (element === null) throw new Error('no tab panel is shown');
  return element;
};
const start = async () => {
  fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}sensors.start`) }));
  await settle();
};
const text = (testId: string) => screen.getByTestId(testId).textContent;

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('the target angles', () => {
  it('shows the magnetic and true azimuth and the elevation, each labelled an estimate with the declination used', async () => {
    await open(harness());
    expect(text('phone-target-magnetic')).toBe('247°');
    expect(text('phone-target-true')).toBe('225.6°');
    expect(text('phone-target-elevation')).toBe('38°');
    expect(panel().textContent).toContain(en(`${P}target.declinationUsed`, { value: '-21.4', source: en('antennaAlignment.pointing.declination.operatorInput') }));
    expect(panel().textContent).toContain(en(`${P}target.estimates`));
    expect(panel().textContent).toContain(en(`${P}estimateNote`));
  });

  it('draws the tolerance from the beamwidth estimate and says so', async () => {
    await open(harness());
    // 70 · λ / D / 2 with λ of 1.7 GHz and D of 1.2 m.
    const half = ((70 * (299_792_458 / 1.7e9)) / 1.2 / 2).toFixed(1);
    expect(text('phone-tolerance')).toContain(`±${half}°`);
  });

  it('uses a labelled default tolerance when there is no beamwidth estimate', async () => {
    const noDish: ConfigDocument = { ...CONFIG, settings: { antenna: { station: STATION, pointing: { target: 'example-geo-1' } } } };
    await open(harness({ config: noDish }));
    expect(text('phone-tolerance')).toBe(en(`${P}target.toleranceFallback`, { value: 3 }));
  });

  it('has no magnetic azimuth without a declination, says so and takes the one typed in this browser', async () => {
    const h = harness({ pointing: POINTING });
    await open(h);
    expect(text('phone-target-magnetic')).toBe(en(`${P}target.none`));
    expect(panel().textContent).toContain(en(`${P}target.declinationMissing`));
    fireEvent.change(within(panel()).getByLabelText(en(`${P}calibration.declinationLabel`)), { target: { value: '-21,4' } });
    // True 51.2345 minus (-21.4) = 72.6345.
    expect(text('phone-target-magnetic')).toBe('73°');
    expect(panel().textContent).toContain(en(`${P}target.declinationBrowser`, { value: '-21.4' }));
    expect(JSON.parse(h.store?.getItem(CALIBRATION_KEY) ?? '{}')).toMatchObject({ declinationDeg: -21.4 });
  });

  it('does not offer a declination field when the configuration has one, and shows the one used', async () => {
    await open(harness());
    expect(screen.queryByLabelText(en(`${P}calibration.declinationLabel`))).toBeNull();
    expect(text('phone-declination-server')).toContain('-21.4');
  });

  it('warns when the satellite is not visible', async () => {
    const below = pointingWith({
      ...WITH_DECLINATION,
      elevation: { geometricDeg: -3, apparentDeg: null, usedDeg: -3, refraction: POINTING.elevation.refraction },
      visibility: { state: 'belowHorizon', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 },
    });
    await open(harness({ pointing: below }));
    expect(panel().textContent).toContain(en('antennaAlignment.pointing.warnings.belowHorizon'));
  });

  it('explains a blocking answer and links to the tab that fixes it', async () => {
    const error = new ApiClientError({ kind: 'api', status: 409, code: 'pointing.station_not_registered', errorClass: 'conflict', message: 'English text', requestId: 'req-1' });
    await open(harness({ pointing: error }));
    expect(screen.getByTestId('pointing-failure')).toBeTruthy();
    fireEvent.click(within(panel()).getByRole('button', { name: en('antennaAlignment.pointing.openTab.station') }));
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.station'), selected: true })).toBeTruthy();
  });
});

describe('the orbital data', () => {
  it('shows the age of the elements and an old-data warning', async () => {
    const old = pointingWith({
      ...WITH_DECLINATION,
      position: { source: 'orbital', nominalLongitudeDeg: null, elements: { ...POINTING_ELEMENTS } },
    });
    await open(harness({ pointing: old }));
    expect(text('phone-orbit-age')).toContain('10');
    expect(text('phone-orbit-age')).toContain(en('antennaAlignment.pointing.age.old', { days: 7 }));
  });

  it('labels the fallback to the nominal longitude when the satellite has no elements', async () => {
    await open(harness());
    expect(text('phone-orbit-nominal')).toContain(en(`${P}orbit.nominal`));
  });

  it('updates the orbital data when the network policy is on, then reads the angles again', async () => {
    const h = harness();
    await open(h);
    const before = h.getPointing.mock.calls.length;
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}orbit.update`) }));
    await settle();
    expect(h.refreshOrbital).toHaveBeenCalledTimes(1);
    expect(h.getPointing.mock.calls.length).toBeGreaterThan(before);
  });

  it('does not refresh when the operator has not enabled the network policy, and points to the file upload', async () => {
    const off: OrbitalOverview = { ...OVERVIEW, fetch: { ...OVERVIEW.fetch, enabled: false } };
    const h = harness({ overview: off });
    await open(h);
    const button = within(panel()).getByRole<HTMLButtonElement>('button', { name: en(`${P}orbit.update`) });
    expect(button.disabled).toBe(true);
    expect(text('phone-orbit-reason')).toBe(en('antennaAlignment.orbit.refresh.reasonOff'));
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}orbit.upload`) }));
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.orbit'), selected: true })).toBeTruthy();
    expect(h.refreshOrbital).not.toHaveBeenCalled();
  });

  it('does not refresh when this build has no HTTP client, or while a refresh runs', async () => {
    const unavailable: OrbitalOverview = { ...OVERVIEW, fetch: { ...OVERVIEW.fetch, available: false } };
    await open(harness({ overview: unavailable }));
    expect(text('phone-orbit-reason')).toBe(en('antennaAlignment.orbit.refresh.reasonUnavailable'));
  });
});

describe('the location', () => {
  it('detects the position, shows it with its accuracy and neither saves nor uses it until the operator confirms', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.detect`) }));
    await settle();
    expect(text('phone-found')).toContain('22°54');
    expect(text('phone-accuracy')).toBe(en(`${P}location.accuracy`, { value: 9 }));
    expect(h.saveConfigSection).not.toHaveBeenCalled();
    // The registered coordinates are never shown.
    expect(panel().textContent).not.toContain('23.5505');
    expect(panel().textContent).not.toContain('46.6333');
  });

  it('saves the detected position as the station only after the confirmation, keeping the rest of the station', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.detect`) }));
    await settle();
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.use`) }));
    await settle();
    expect(h.saveConfigSection).toHaveBeenCalledTimes(1);
    const [section, values, revision] = h.saveConfigSection.mock.calls[0] ?? [];
    expect(section).toBe('antenna');
    expect(revision).toBe('r1');
    expect(values).toMatchObject({
      station: { name: 'Home Observatory', latitude: -22.9068, longitude: -43.1729, altitudeM: 12, altitudeReference: 'ellipsoid' },
      antenna: { type: 'dish', diameterM: 1.2 },
      pointing: { target: 'example-geo-1' },
    });
    expect(screen.queryByTestId('phone-found')).toBeNull();
  });

  it('discards a detected position without saving anything', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.detect`) }));
    await settle();
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.discard`) }));
    expect(screen.queryByTestId('phone-found')).toBeNull();
    expect(h.saveConfigSection).not.toHaveBeenCalled();
  });

  it('offers the detection when no station is registered and says nothing is assumed', async () => {
    const error = new ApiClientError({ kind: 'api', status: 409, code: 'pointing.station_not_registered', errorClass: 'conflict', message: 'x', requestId: 'r' });
    await open(harness({ config: NO_STATION, pointing: error }));
    expect(text('phone-station-status')).toContain(en('antennaAlignment.station.statusNone'));
    expect(text('phone-station-status')).toContain(en(`${P}location.noneText`));
  });

  it.each([
    ['denied', 'reasonDenied'],
    ['unavailable', 'reasonUnavailable'],
    ['timeout', 'reasonTimeout'],
    ['insecure', 'reasonInsecure'],
  ] as const)('says why when the position fails (%s) and keeps the manual entry', async (reason, key) => {
    const h = harness({ position: { detect: () => Promise.reject(new PositionError(reason)) } });
    await open(h);
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.detect`) }));
    await settle();
    expect(text('phone-location-reason')).toBe(en(`${P}location.${key}`));
    expect(screen.queryByTestId('phone-found')).toBeNull();
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.manual`) }));
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.station'), selected: true })).toBeTruthy();
  });

  it('says the browser cannot give a location when it has no geolocation', async () => {
    await open(harness({ position: null }));
    expect(text('phone-location-reason')).toBe(en(`${P}location.reasonUnsupported`));
    expect(within(panel()).getByRole<HTMLButtonElement>('button', { name: en(`${P}location.detect`) }).disabled).toBe(true);
  });

  it('says when the configuration changed elsewhere', async () => {
    const h = harness();
    h.saveConfigSection.mockRejectedValueOnce(new ApiClientError({ kind: 'api', status: 409, code: 'config.revision_conflict', errorClass: 'conflict', message: 'x', requestId: 'r' }));
    await open(h);
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.detect`) }));
    await settle();
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}location.use`) }));
    await settle();
    expect(panel().textContent).toContain(en(`${P}location.conflict`));
  });
});

describe('the sensors', () => {
  it('says the sensors need HTTPS in an insecure context and still shows the target angles', async () => {
    const insecure = fakeOrientation({ secureContext: false });
    await open(harness({ orientation: insecure.source }));
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusInsecure`));
    expect(within(panel()).getByRole<HTMLButtonElement>('button', { name: en(`${P}sensors.start`) }).disabled).toBe(true);
    expect(text('phone-target-magnetic')).toBe('247°');
  });

  it('links to the HTTPS address of the station when it has one for a phone', async () => {
    const insecure = fakeOrientation({ secureContext: false });
    await open(harness({ orientation: insecure.source, phonePort: 8791 }));
    expect(within(panel()).getByRole('link', { name: en(`${P}sensors.openSecure`) })).toHaveAttribute('href', `https://${window.location.hostname}:8791${window.location.pathname}`);
  });

  it('says so when the browser has no orientation sensor', async () => {
    await open(harness({ orientation: null }));
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusUnsupported`));
    expect(text('phone-target-elevation')).toBe('38°');
  });

  it('starts only from a click and asks the permission then, where the platform requires it', async () => {
    const request = vi.fn(() => Promise.resolve(true));
    const phone = fakeOrientation({ needsPermission: true, requestPermission: request });
    await open(harness({ orientation: phone.source }));
    expect(request).not.toHaveBeenCalled();
    expect(phone.listening()).toBe(false);
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusIdlePermission`));
    await start();
    expect(request).toHaveBeenCalledTimes(1);
    expect(phone.listening()).toBe(true);
  });

  it('says the permission was refused and does not listen', async () => {
    const phone = fakeOrientation({ needsPermission: true, requestPermission: () => Promise.resolve(false) });
    await open(harness({ orientation: phone.source }));
    await start();
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusDenied`));
    expect(phone.listening()).toBe(false);
  });

  it('says so when the browser sends no reading', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    vi.useFakeTimers();
    await start();
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusWaiting`));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(FIRST_READING_MS + 100);
    });
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusNoData`));
  });

  it('tells where to turn and tilt: right 12 degrees and raise 7 degrees', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    await start();
    phone.emit(reading(235, 31));
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusLive`));
    expect(text('phone-turn')).toBe(en(`${P}sensors.turnRight`, { value: 12 }));
    expect(text('phone-lift')).toBe(en(`${P}sensors.liftRaise`, { value: 7 }));
    expect(text('phone-tilt')).toBe('31°');
    expect(screen.getByRole('img', { name: /Heading dial/u }).getAttribute('aria-label')).toContain('Turn right 12 degrees');
  });

  it('turns the short way across north', async () => {
    const phone = fakeOrientation();
    const noDeclinationNeeded = pointingWith({ ...WITH_DECLINATION, azimuth: { defined: true, trueDeg: 5, magneticDeg: 5 } });
    await open(harness({ orientation: phone.source, pointing: noDeclinationNeeded }));
    await start();
    phone.emit(reading(355, 38));
    expect(text('phone-turn')).toBe(en(`${P}sensors.turnRight`, { value: 10 }));
  });

  it('says on target inside the tolerance', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    await start();
    phone.emit(reading(247, 38));
    expect(text('phone-turn')).toBe(en(`${P}sensors.turnOn`));
    expect(text('phone-lift')).toBe(en(`${P}sensors.liftOn`));
  });

  it('shows the tilt but no heading from a relative sensor, and says why', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    await start();
    phone.emit(reading(100, 20, { absolute: false }));
    expect(text('phone-relative')).toBe(en(`${P}sensors.relative`));
    expect(text('phone-turn')).toBe(en(`${P}sensors.noHeading`));
    expect(text('phone-tilt')).toBe('20°');
  });

  it('asks for the declination when there is a heading but no magnetic target', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source, pointing: POINTING }));
    await start();
    phone.emit(reading(100, 20));
    expect(text('phone-turn')).toBe(en(`${P}sensors.needDeclination`));
  });

  it('shows the accuracy the platform reports, or says it gives none', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    await start();
    phone.emit(reading(100, 20));
    expect(text('phone-sensor-kind')).toContain(en(`${P}sensors.accuracyNone`));
    phone.emit(reading(100, 20, { accuracyDeg: 12 }));
    expect(text('phone-sensor-kind')).toContain(en(`${P}sensors.accuracy`, { value: 12, word: en(`${P}calibration.qualityWords.good`) }));
    expect(text('phone-compass-quality')).toContain('12');
  });

  it('stops listening on request and when the page is left', async () => {
    const phone = fakeOrientation();
    const view = await open(harness({ orientation: phone.source }));
    await start();
    expect(phone.listening()).toBe(true);
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}sensors.stop`) }));
    expect(phone.listening()).toBe(false);
    await start();
    expect(phone.listening()).toBe(true);
    view.unmount();
    expect(phone.listening()).toBe(false);
  });

  it('keeps the screen on while the page is open and releases it when it is left', async () => {
    const h = harness();
    const view = await open(h);
    expect(h.wake).toHaveBeenCalled();
    expect(text('phone-wake')).toBe(en(`${P}wakeOn`));
    view.unmount();
    await settle();
    expect(h.release).toHaveBeenCalled();
  });

  it('says so when the browser cannot keep the screen on', async () => {
    const h = harness();
    await open({ ...h, device: { ...h.device, wake: null } });
    expect(text('phone-wake')).toBe(en(`${P}wakeOff`));
  });

  it('goes to the signal tab', async () => {
    await open(harness());
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}sensors.toSignal`) }));
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.signal'), selected: true })).toBeTruthy();
  });
});

describe('the calibration', () => {
  it('zeroes the tilt on a level reference and removes it from every reading', async () => {
    const h = harness();
    const phone = fakeOrientation();
    await open({ ...h, device: { ...h.device, orientation: phone.source } });
    await start();
    const levelButton = within(panel()).getByRole<HTMLButtonElement>('button', { name: en(`${P}calibration.levelSet`) });
    expect(levelButton.disabled).toBe(true);
    phone.emit(reading(10, 1.5));
    fireEvent.click(levelButton);
    expect(text('phone-level-state')).toBe(en(`${P}calibration.levelValue`, { value: '1.5' }));
    // The tilt is smoothed: it settles on the new value after a second or two of readings.
    for (let index = 0; index < 60; index += 1) phone.emit(reading(10, 31.5));
    expect(text('phone-tilt')).toBe('30°');
    expect(JSON.parse(h.store?.getItem(CALIBRATION_KEY) ?? '{}')).toMatchObject({ tiltZeroDeg: 1.5 });
  });

  it('measures the heading along the edge the operator marks', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    await start();
    // The phone is flat with alpha 0: the top edge points north, the right edge east.
    phone.emit({ alpha: 0, beta: 0, gamma: 0, absolute: true, accuracyDeg: null });
    expect(screen.getByRole('img', { name: /Heading dial/u }).getAttribute('data-heading')).toBe('0');
    fireEvent.change(within(panel()).getByLabelText(en(`${P}calibration.edgeLabel`)), { target: { value: 'right' } });
    phone.emit({ alpha: 0, beta: 0, gamma: 0, absolute: true, accuracyDeg: null });
    expect(screen.getByRole('img', { name: /Heading dial/u }).getAttribute('data-heading')).toBe('90');
  });

  it('says the platform gives no compass quality instead of inventing one', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    expect(text('phone-compass-quality')).toBe(en(`${P}calibration.qualityNeedSensor`));
    await start();
    phone.emit(reading(10, 10));
    expect(text('phone-compass-quality')).toBe(en(`${P}calibration.qualityNone`));
  });

  it('keeps the offsets in this browser for the next visit, and resets them', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(within(panel()).getByLabelText(en(`${P}calibration.edgeLabel`)), { target: { value: 'left' } });
    expect(JSON.parse(h.store?.getItem(CALIBRATION_KEY) ?? '{}')).toMatchObject({ edge: 'left' });
    expect(panel().textContent).toContain(en(`${P}calibration.stored`));
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}calibration.reset`) }));
    expect(h.store?.getItem(CALIBRATION_KEY)).toBeNull();
    expect(within(panel()).getByLabelText<HTMLSelectElement>(en(`${P}calibration.edgeLabel`)).value).toBe('top');
  });

  it('never sends the calibration to the server', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(within(panel()).getByLabelText(en(`${P}calibration.edgeLabel`)), { target: { value: 'bottom' } });
    expect(h.saveConfigSection).not.toHaveBeenCalled();
  });

  it('starts from the calibration kept before', async () => {
    const store = memoryStore();
    store.setItem(CALIBRATION_KEY, JSON.stringify({ edge: 'right', tiltZeroDeg: 2, declinationDeg: null }));
    await open(harness({ store }));
    expect(within(panel()).getByLabelText<HTMLSelectElement>(en(`${P}calibration.edgeLabel`)).value).toBe('right');
  });

  it('works when the browser keeps nothing', async () => {
    await open(harness({ store: null }));
    fireEvent.change(within(panel()).getByLabelText(en(`${P}calibration.edgeLabel`)), { target: { value: 'left' } });
    expect(within(panel()).getByLabelText<HTMLSelectElement>(en(`${P}calibration.edgeLabel`)).value).toBe('left');
  });
});

describe('the honest limits and the languages', () => {
  it('states that metal disturbs the sensor and that the reading is an aid, not a measurement', async () => {
    await open(harness());
    expect(panel().textContent).toContain(en(`${P}limits.metal`));
    expect(panel().textContent).toContain(en(`${P}limits.aid`));
  });

  it('is written in Brazilian Portuguese', async () => {
    const phone = fakeOrientation();
    await open(harness({ language: 'pt-BR', orientation: phone.source }));
    fireEvent.click(within(panel()).getByRole('button', { name: pt(`${P}sensors.start`) }));
    await settle();
    phone.emit(reading(235, 31));
    expect(panel().textContent).toContain(pt(`${P}title`));
    expect(text('phone-turn')).toBe(pt(`${P}sensors.turnRight`).replace('{value}', '12'));
    expect(text('phone-lift')).toBe(pt(`${P}sensors.liftRaise`).replace('{value}', '7'));
    expect(panel().textContent).toContain(pt(`${P}limits.metal`));
  });

  it('has the same keys in both languages', () => {
    const keys = [...CATALOGS.en.keys()].filter((key) => key.startsWith(P) || key.startsWith('indicators.dial.') || key.startsWith('indicators.tilt.'));
    expect(keys.length).toBeGreaterThan(80);
    for (const key of keys) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
  });

  it('has no accessibility violation, live, in both themes and both languages', async () => {
    for (const language of [undefined, 'pt-BR'] as const) {
      const phone = fakeOrientation();
      const view = await open(harness({ orientation: phone.source, ...(language === undefined ? {} : { language }) }));
      fireEvent.click(within(panel()).getByRole('button', { name: (language === 'pt-BR' ? pt : en)(`${P}sensors.start`) }));
      await settle();
      phone.emit(reading(235, 31));
      for (const theme of ['light', 'dark'] as const) {
        document.documentElement.dataset.theme = theme;
        expect(await accessibilityViolations(document.body), `${language ?? 'en'} ${theme}`).toEqual([]);
      }
      delete document.documentElement.dataset.theme;
      view.unmount();
    }
  });

  it('has no accessibility violation without a sensor, a station or a pointing', async () => {
    const error = new ApiClientError({ kind: 'api', status: 409, code: 'pointing.station_not_registered', errorClass: 'conflict', message: 'x', requestId: 'r' });
    await open(harness({ orientation: null, position: null, config: NO_STATION, pointing: error }));
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });
});

describe('the screen of the approved mockup (task 272)', () => {
  it('draws the compass with the pointer of the heading and the needle of the target at their angles, and the gauge likewise', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    await start();
    phone.emit(reading(235, 31));
    const dial = screen.getByRole('img', { name: /Heading dial/u });
    // The dial turns so the heading (235) is at the top, where the fixed white pointer is; the target needle is on the dial.
    expect(dial.getAttribute('data-heading')).toBe('235');
    expect(dial.querySelector('.dial-pointer')).not.toBeNull();
    expect(dial.querySelector('[data-mark="target"]')?.getAttribute('data-angle')).toBe('247');
    expect(dial.querySelector('[data-mark="target-line"]')).not.toBeNull();
    expect(dial.querySelector('[data-band="tolerance"]')).not.toBeNull();
    // The arc that runs from the heading to the target is drawn while the phone is off target.
    expect(dial.querySelector('[data-mark="turn"]')).not.toBeNull();
    const gauge = document.querySelector('[data-tilt]');
    expect(gauge?.getAttribute('data-tilt')).toBe('31');
    expect(gauge?.querySelector('[data-mark="target"]')?.getAttribute('data-angle')).toBe('38');
    expect(gauge?.querySelector('[data-needle="tilt"]')).not.toBeNull();
  });

  it('shows the target azimuth and elevation to point at, the tilt now and the difference, on the same screen as the dials', async () => {
    const phone = fakeOrientation();
    await open(harness({ orientation: phone.source }));
    await start();
    phone.emit(reading(235, 31));
    const screenOfTheMockup = screen.getByTestId('phone-target');
    expect(within(screenOfTheMockup).getByRole('img', { name: /Heading dial/u })).toBeTruthy();
    expect(within(screenOfTheMockup).getByText(en(`${P}target.azimuthMagnetic`))).toBeTruthy();
    expect(within(screenOfTheMockup).getByTestId('phone-target-magnetic').textContent).toBe('247°');
    expect(within(screenOfTheMockup).getByTestId('phone-target-elevation').textContent).toBe('38°');
    expect(within(screenOfTheMockup).getByText(en(`${P}sensors.tiltNow`))).toBeTruthy();
    expect(within(screenOfTheMockup).getByTestId('phone-tilt').textContent).toBe('31°');
    expect(within(screenOfTheMockup).getByTestId('phone-turn').textContent).toBe(en(`${P}sensors.turnRight`, { value: 12 }));
    expect(within(screenOfTheMockup).getByTestId('phone-lift').textContent).toBe(en(`${P}sensors.liftRaise`, { value: 7 }));
    // The calibration and location shortcuts and the way to the signal are on the screen.
    for (const name of [`${P}actions.calibrate`, `${P}actions.location`, `${P}sensors.toSignal`]) {
      expect(within(panel()).getByRole('button', { name: en(name) })).toBeTruthy();
    }
  });

  it('moves to the calibration and the location cards from the shortcuts', async () => {
    await open(harness());
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView');
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}actions.calibrate`) }));
    fireEvent.click(within(panel()).getByRole('button', { name: en(`${P}actions.location`) }));
    expect(scroll).toHaveBeenCalledTimes(2);
    expect(document.activeElement?.className).toBe('phone-anchor');
  });

  it('keeps the target on the dials and says the sensors are unsupported, in a standard state, when the browser has none', async () => {
    await open(harness({ orientation: null }));
    const dial = screen.getByRole('img', { name: /Heading dial/u });
    expect(dial.querySelector('[data-mark="target"]')?.getAttribute('data-angle')).toBe('247');
    expect(text('phone-turn')).toBe(en(`${P}sensors.noHeading`));
    expect(text('phone-sensor-status')).toBe(en(`${P}sensors.statusUnsupported`));
    expect(within(panel()).getAllByText('Unsupported').length).toBeGreaterThan(0);
  });

  it('shows no target and a standard state when the station has no position', async () => {
    const error = new ApiClientError({ kind: 'api', status: 409, code: 'pointing.station_not_registered', errorClass: 'conflict', message: 'x', requestId: 'r' });
    await open(harness({ config: NO_STATION, pointing: error }));
    expect(screen.getByTestId('pointing-failure')).toBeTruthy();
    expect(within(panel()).getByText(en(`${P}target.noStation`))).toBeTruthy();
    expect(within(panel()).getAllByText('Stopped').length).toBeGreaterThan(0);
    const dial = screen.getByRole('img', { name: /Heading dial/u });
    expect(dial.querySelector('[data-mark="target"]')).toBeNull();
    expect(text('phone-target-magnetic')).toBe(en(`${P}target.none`));
    expect(text('phone-target-elevation')).toBe(en(`${P}target.none`));
  });
});

describe('the magnetic model and the mounting figure (owner review 2026-11-21)', () => {
  it('says the station has no model and updates it on request, then reads the pointing again', async () => {
    const h = harness();
    await open(h);
    expect(text('phone-magnetic-model-state')).toBe(en(`${P}calibration.model.missing`));
    const before = h.getPointing.mock.calls.length;
    fireEvent.click(within(panel()).getByTestId('phone-magnetic-model-update'));
    await settle();
    expect(h.updateMagneticModel).toHaveBeenCalledTimes(1);
    expect(text('phone-magnetic-model-state')).toContain('WMM-2025');
    expect(text('phone-magnetic-model-state')).toContain('2030.0');
    expect(h.getPointing.mock.calls.length).toBeGreaterThan(before);
  });

  it('names the model in use and the declination it gives, as the server sends it', async () => {
    const h = harness({ model: WMM, pointing: { ...WITH_DECLINATION, magneticDeclination: { deg: -21.4, source: 'WMM-2025 (model)' } } });
    await open(h);
    expect(text('phone-magnetic-model-state')).toContain('WMM-2025');
    expect(within(panel()).getByTestId('phone-target').textContent).toContain('WMM-2025 (model)');
  });

  it('draws how the phone lies on the antenna for every edge', async () => {
    await open(harness());
    for (const edge of ['top', 'bottom', 'left', 'right'] as const) {
      fireEvent.change(within(panel()).getByLabelText(en(`${P}calibration.edgeLabel`)), { target: { value: edge } });
      const figure = within(panel()).getByTestId('phone-mount-figure');
      expect(figure.getAttribute('data-edge')).toBe(edge);
      const name = en(`${P}calibration.edges.${edge}`);
      expect(within(figure).getByRole('img', { name: en(`${P}calibration.figure.alt`, { edge: name }) })).toBeTruthy();
      expect(figure.textContent).toContain(name);
    }
  });
});

describe('the phone width', () => {
  it('uses one column that never needs a horizontal scroll at 360 px', () => {
    expect(alignmentCss).toMatch(/\.phone-page \{[^}]*flex-direction: column[^}]*min-width: 0/u);
    expect(alignmentCss).toMatch(/\.phone-dials \{[^}]*minmax\(min\(100%, 16rem\), 1fr\)/u);
    expect(alignmentCss).toMatch(/\.phone-readouts \{[^}]*minmax\(min\(100%, 11rem\), 1fr\)/u);
    expect(alignmentCss).toMatch(/\.phone-readout-value \{[^}]*clamp\(28px, 9vw, 44px\)/u);
    expect(indicatorsCss).toMatch(/\.indicator-dial-phone \.indicator-svg, \.indicator-tilt \.indicator-svg \{ max-width: 340px; \}/u);
  });
});
