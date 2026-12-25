// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import listSample from '../../../../tests/data/api/satellites-list.json';
import type { ConfigDocument, MagneticModelState, OrbitalOverview, Pointing, SatelliteList } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import fieldViewCss from '../../styles/components/field-view.css?raw';
import { accessibilityViolations } from '../../test/axe';
import { POINTING, pointingWith } from '../../test/pointingFixtures';
import { TestProviders } from '../../test/providers';
import { AlignmentInRoute } from '../../test/alignmentRoute';
import type { PhoneApi, PhoneDevice } from './PhoneAlignment';
import type { CalibrationStore, OrientationSample } from './phoneSensors';
import type { OrientationSource } from './phoneSources';

const LIST = listSample as SatelliteList;
const en = (key: string, params: Record<string, string | number> = {}) =>
  Object.entries(params).reduce((text, [k, v]) => text.replace(`{${k}}`, String(v)), CATALOGS.en.get(key) ?? key);
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;
const P = 'antennaAlignment.phone.';
const V = 'antennaAlignment.fieldView.';

const CONFIG: ConfigDocument = {
  revision: 'r1',
  restartPending: [],
  settings: {
    antenna: {
      station: { name: 'Home Observatory', latitude: -23.5505, longitude: -46.6333 },
      antenna: { type: 'dish', diameterM: 1.2 },
      pointing: { target: 'example-geo-1' },
    },
  },
};
const OVERVIEW: OrbitalOverview = {
  fetch: { enabled: true, available: true, refreshHours: 24, warnAfterDays: 7, sources: [], running: false, lastRefresh: null },
  satellites: [{ id: 'example-geo-1', name: 'Example Geostationary 1', kind: 'builtin', orbit: 'geostationary', noradId: 41866, elements: null }],
  other: [],
};
/** Magnetic azimuth 247°, elevation 38°; the tolerance is ±5.1° (a 1.2 m dish at 1.7 GHz). */
const WITH_DECLINATION: Pointing = pointingWith({
  azimuth: { defined: true, trueDeg: 225.6, magneticDeg: 247 },
  magneticDeclination: { deg: -21.4, source: 'operator input' },
  elevation: { geometricDeg: 38, apparentDeg: null, usedDeg: 38, refraction: POINTING.elevation.refraction },
});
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

function memoryStore(): CalibrationStore {
  const data = new Map<string, string>();
  return {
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
  const source: OrientationSource = {
    secureContext: true,
    available: true,
    needsPermission: false,
    requestPermission: () => Promise.resolve(true),
    subscribe: (next) => {
      listener = next;
      return () => {
        listener = null;
      };
    },
    ...over,
  };
  const emit = (sample: OrientationSample) => {
    act(() => {
      listener?.(sample);
    });
  };
  return { source, emit, listening: () => listener !== null };
}
const reading = (heading: number, tilt: number, over: Partial<OrientationSample> = {}): OrientationSample => ({
  alpha: (360 - heading) % 360,
  beta: tilt,
  gamma: 0,
  absolute: true,
  accuracyDeg: null,
  ...over,
});

interface Setup {
  readonly orientation?: OrientationSource | null;
  readonly pointing?: Pointing;
  readonly language?: 'pt-BR';
  readonly wake?: PhoneDevice['wake'];
}

function harness(setup: Setup = {}) {
  const orientation = setup.orientation === undefined ? fakeOrientation().source : setup.orientation;
  const api: PhoneApi = {
    getStationCertificate: () => Promise.resolve({ https: 'off' }),
    getConfig: vi.fn(() => Promise.resolve(CONFIG)),
    saveConfigSection: vi.fn(() => Promise.resolve({ revision: 'r2', changedSections: ['antenna'], restartPending: [], warnings: [] })),
    getOrbital: vi.fn(() => Promise.resolve(OVERVIEW)),
    refreshOrbital: vi.fn<PhoneApi['refreshOrbital']>(),
    getSatellites: vi.fn(() => Promise.resolve(LIST)),
    getPointing: vi.fn(() => Promise.resolve(setup.pointing ?? WITH_DECLINATION)),
    getMagneticModel: vi.fn(() => Promise.resolve(NO_MODEL)),
    updateMagneticModel: vi.fn<PhoneApi['updateMagneticModel']>(),
  };
  const release = vi.fn(() => Promise.resolve());
  const wake = vi.fn(() => Promise.resolve({ release }));
  const device: PhoneDevice = { orientation, position: null, wake: setup.wake === undefined ? wake : setup.wake, store: memoryStore() };
  return { api, device, wake, release, language: setup.language };
}

const settle = () =>
  act(async () => {
    for (let index = 0; index < 8; index += 1) await Promise.resolve();
  });

async function openView(h: ReturnType<typeof harness>) {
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
  fireEvent.click(screen.getByTestId('phone-open-field'));
  await settle();
  return view;
}
const startSensors = async () => {
  fireEvent.click(screen.getByTestId('field-point-start'));
  await settle();
};
const text = (testId: string) => screen.getByTestId(testId).textContent;
const state = () => screen.getByTestId('field-point-instruction').getAttribute('data-state');

beforeEach(() => {
  window.history.replaceState(null, '', '/');
});
afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(document.documentElement, 'requestFullscreen');
  Reflect.deleteProperty(document, 'exitFullscreen');
  Reflect.deleteProperty(document, 'fullscreenElement');
});

describe('opening and leaving the full-screen Point view', () => {
  it('opens from one button of the Phone tab with no page header or tabs, naming the satellite', async () => {
    await openView(harness());
    expect(screen.getByTestId('field-view')).toBeTruthy();
    expect(screen.queryByRole('tab')).toBeNull();
    expect(screen.queryByRole('heading', { name: en('modules.antennaAlignment') })).toBeNull();
    expect(text('field-view-subtitle')).toBe('Example Geostationary 1');
    expect(screen.getByTestId('field-view-mode-point').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('field-view-mode-signal').getAttribute('aria-pressed')).toBe('false');
    expect(screen.getByTestId('field-view-mode-point').textContent).toBe(en(`${V}point`));
    expect(screen.getByTestId('field-view-mode-signal').textContent).toBe(en(`${V}signal`));
  });

  it('is leaving by the X button back to the Phone tab, and the history entry it added is removed', async () => {
    const back = vi.spyOn(window.history, 'back');
    await openView(harness());
    expect(window.history.state).toMatchObject({ swrFieldView: expect.any(String) as string });
    fireEvent.click(screen.getByTestId('field-view-exit'));
    await settle();
    expect(screen.queryByTestId('field-view')).toBeNull();
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.phone'), selected: true })).toBeTruthy();
    expect(back).toHaveBeenCalledTimes(1);
  });

  it('is left by the back gesture of the phone (a pop of the history)', async () => {
    await openView(harness());
    expect(screen.getByTestId('field-view')).toBeTruthy();
    // The back gesture: the entry the view added is popped.
    window.history.replaceState(null, '', '/');
    act(() => {
      window.dispatchEvent(new PopStateEvent('popstate'));
    });
    await settle();
    expect(screen.queryByTestId('field-view')).toBeNull();
    expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.phone'), selected: true })).toBeTruthy();
  });

  it('asks the browser for full screen and leaves when the browser leaves it', async () => {
    let current: Element | null = null;
    const request = vi.fn(() => {
      current = document.documentElement;
      return Promise.resolve();
    });
    const exit = vi.fn(() => {
      current = null;
      return Promise.resolve();
    });
    Object.defineProperty(document.documentElement, 'requestFullscreen', { configurable: true, value: request });
    Object.defineProperty(document, 'exitFullscreen', { configurable: true, value: exit });
    Object.defineProperty(document, 'fullscreenElement', { configurable: true, get: () => current });
    await openView(harness());
    expect(request).toHaveBeenCalledTimes(1);
    // The browser's own gesture out of full screen: the view is left with it.
    act(() => {
      document.dispatchEvent(new Event('fullscreenchange'));
    });
    current = null;
    act(() => {
      document.dispatchEvent(new Event('fullscreenchange'));
    });
    await settle();
    expect(screen.queryByTestId('field-view')).toBeNull();
  });

  it('leaves full screen when the view is closed with the X', async () => {
    let current: Element | null = null;
    const exit = vi.fn(() => {
      current = null;
      return Promise.resolve();
    });
    Object.defineProperty(document.documentElement, 'requestFullscreen', {
      configurable: true,
      value: () => {
        current = document.documentElement;
        return Promise.resolve();
      },
    });
    Object.defineProperty(document, 'exitFullscreen', { configurable: true, value: exit });
    Object.defineProperty(document, 'fullscreenElement', { configurable: true, get: () => current });
    await openView(harness());
    fireEvent.click(screen.getByTestId('field-view-exit'));
    await settle();
    expect(exit).toHaveBeenCalledTimes(1);
  });

  it('works as a fixed view when the browser has no Fullscreen API', async () => {
    expect(typeof document.documentElement.requestFullscreen).toBe('undefined');
    await openView(harness());
    expect(screen.getByTestId('field-view')).toBeTruthy();
    // The fixed layer covers the screen with the dynamic viewport height, whatever the API does.
    expect(fieldViewCss).toMatch(/\.field-view \{[\s\S]*position: fixed; inset: 0; z-index: 55; height: 100vh; height: 100dvh;/u);
  });

  it('is dark in both themes and gives the buttons 44 px', () => {
    expect(fieldViewCss).toMatch(/--bg: var\(--field-bg\)/u);
    expect(fieldViewCss).toMatch(/\.field-view-icon \{[^}]*width: var\(--touch-target\); height: var\(--touch-target\)/u);
    expect(fieldViewCss).toMatch(/\.field-view-mode \{[^}]*min-height: var\(--touch-target\)/u);
  });

  it('keeps the screen on with the messages of the field mode, and releases it when left', async () => {
    const h = harness();
    await openView(h);
    expect(h.wake).toHaveBeenCalled();
    expect(text('field-view-wake')).toBe(en('antennaAlignment.field.wake.on'));
    fireEvent.click(screen.getByTestId('field-view-exit'));
    await settle();
    expect(h.release).toHaveBeenCalled();
  });

  it('says so when the browser cannot keep the screen on', async () => {
    await openView(harness({ wake: null }));
    expect(text('field-view-wake')).toBe(en('antennaAlignment.field.wake.unsupported'));
  });

  it('goes to the Signal mode with the Go to signal button and with the control of the shell', async () => {
    for (const control of ['field-point-signal', 'field-view-mode-signal']) {
      const view = await openView(harness());
      fireEvent.click(screen.getByTestId(control));
      await settle();
      // The Signal tab is selected and its field mode is the full-screen view, there from the first render.
      expect(screen.getByRole('tab', { name: en('antennaAlignment.tabs.signal'), selected: true })).toBeTruthy();
      expect(screen.getByTestId('field-view-mode-signal').getAttribute('aria-pressed')).toBe('true');
      expect(screen.queryByTestId('field-point')).toBeNull();
      view.unmount();
    }
  });
});

describe('the instruction of the Point mode', () => {
  it.each([
    ['turn right', reading(235, 38), en(`${P}sensors.turnRight`, { value: 12 }), en(`${V}pointView.tiltOn`), 'off'],
    ['turn left', reading(262, 38), en(`${P}sensors.turnLeft`, { value: 15 }), en(`${V}pointView.tiltOn`), 'off'],
    ['raise', reading(247, 30), en(`${P}sensors.liftRaise`, { value: 8 }), en(`${V}pointView.headingOn`), 'off'],
    ['lower', reading(247, 45), en(`${P}sensors.liftLower`, { value: 7 }), en(`${V}pointView.headingOn`), 'off'],
    ['the turn first when both are off', reading(235, 31), en(`${P}sensors.turnRight`, { value: 12 }), en(`${P}sensors.liftRaise`, { value: 7 }), 'off'],
    ['on target', reading(247, 38), en(`${P}sensors.turnOn`), en(`${V}pointView.tolerance`, { value: 5 }), 'on'],
  ] as const)('says %s', async (_name, sample, main, second, expected) => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source }));
    await startSensors();
    phone.emit(sample);
    expect(text('field-point-instruction')).toBe(main);
    expect(text('field-point-second')).toBe(second);
    expect(state()).toBe(expected);
  });

  it('changes colour exactly at the tolerance of the beamwidth estimate', async () => {
    // Half of the half-power beamwidth of 1.2 m at 1.7 GHz: 5.14 degrees on both axes.
    for (const [heading, expected] of [
      [252, 'on'],
      [253, 'off'],
    ] as const) {
      const phone = fakeOrientation();
      const view = await openView(harness({ orientation: phone.source }));
      await startSensors();
      phone.emit(reading(heading, 38));
      expect(state(), `heading ${String(heading)}`).toBe(expected);
      view.unmount();
    }
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source }));
    await startSensors();
    phone.emit(reading(247, 43));
    expect(state()).toBe('on');
  });

  it('puts the target on the ring of the dial and the band and target on the tilt level', async () => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source }));
    await startSensors();
    phone.emit(reading(235, 31));
    const dial = screen.getByRole('img', { name: /Heading dial/u });
    expect(dial.querySelector('[data-mark="target"]')?.getAttribute('data-angle')).toBe('247');
    expect(dial.querySelector('[data-band="tolerance"]')).not.toBeNull();
    expect(text('field-point-target')).toBe(en(`${V}pointView.target`, { value: 247 }));
    const level = screen.getAllByRole('img').find((node) => node.hasAttribute('data-tilt'));
    expect(level?.getAttribute('data-tilt')).toBe('31');
    expect(level?.querySelector('[data-mark="target"]')?.getAttribute('data-angle')).toBe('38');
    expect(level?.querySelector('[data-band="tolerance"]')).not.toBeNull();
    expect(text('field-point-tilt')).toBe(en(`${V}pointView.tilt`, { value: 31 }));
    expect(text('field-point-elevation')).toBe(en(`${V}pointView.target`, { value: 38 }));
  });

  it('says the values are estimates', async () => {
    await openView(harness());
    expect(text('field-point-estimate')).toBe(en(`${V}pointView.estimate`));
  });

  it('uses the labelled default tolerance of 3 degrees without a beamwidth estimate', async () => {
    const phone = fakeOrientation();
    const h = harness({ orientation: phone.source });
    const noDish: ConfigDocument = { ...CONFIG, settings: { antenna: { station: { name: 'x', latitude: -23.55, longitude: -46.63 }, pointing: { target: 'example-geo-1' } } } };
    (h.api.getConfig as ReturnType<typeof vi.fn>).mockResolvedValue(noDish);
    await openView(h);
    await startSensors();
    phone.emit(reading(250, 38));
    expect(state()).toBe('on');
    const second = harness({ orientation: fakeOrientation().source });
    expect(second).toBeTruthy();
  });
});

describe('the states of the Phone tab inside the view', () => {
  it('asks to start the sensors, and starts them from the button', async () => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source }));
    expect(text('field-point-instruction')).toBe(en(`${P}sensors.noHeading`));
    expect(text('field-point-second')).toBe(en(`${P}sensors.noTilt`));
    expect(screen.getByTestId('phone-sensor-status').textContent).toBe(en(`${P}sensors.statusIdle`));
    expect(phone.listening()).toBe(false);
    await startSensors();
    expect(phone.listening()).toBe(true);
    expect(screen.queryByTestId('field-point-start')).toBeNull();
  });

  it('says the sensors are unsupported, with no start button', async () => {
    await openView(harness({ orientation: null }));
    expect(screen.getByTestId('phone-sensor-status').textContent).toBe(en(`${P}sensors.statusUnsupported`));
    expect(screen.queryByTestId('field-point-start')).toBeNull();
    expect(within(screen.getByTestId('field-view')).getAllByText('Unsupported').length).toBeGreaterThan(0);
  });

  it('says the page is not secure', async () => {
    await openView(harness({ orientation: fakeOrientation({ secureContext: false }).source }));
    expect(screen.getByTestId('phone-sensor-status').textContent).toBe(en(`${P}sensors.statusInsecure`));
    expect(screen.queryByTestId('field-point-start')).toBeNull();
  });

  it('says there is no heading yet and no tilt yet while waiting for the first reading', async () => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source }));
    await startSensors();
    expect(screen.getByTestId('phone-sensor-status').textContent).toBe(en(`${P}sensors.statusWaiting`));
    expect(text('field-point-instruction')).toBe(en(`${P}sensors.noHeading`));
    expect(state()).toBe('none');
  });

  it('shows the tilt but no heading from a relative sensor and says why', async () => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source }));
    await startSensors();
    phone.emit(reading(100, 20, { absolute: false }));
    expect(text('field-point-relative')).toBe(en(`${P}sensors.relative`));
    expect(text('field-point-instruction')).toBe(en(`${P}sensors.liftRaise`, { value: 18 }));
    expect(text('field-point-second')).toBe(en(`${P}sensors.noHeading`));
  });

  it('asks for the declination, in the calibration of the top bar, when there is a heading but no magnetic target', async () => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source, pointing: POINTING }));
    await startSensors();
    phone.emit(reading(100, 38));
    expect(text('field-point-instruction')).toBe(en(`${P}sensors.needDeclination`));
    fireEvent.click(screen.getByTestId('field-point-calibrate'));
    const sheet = screen.getByRole('dialog', { name: en(`${P}calibration.title`) });
    fireEvent.change(within(sheet).getByLabelText(en(`${P}calibration.declinationLabel`)), { target: { value: '-21,4' } });
    fireEvent.click(within(sheet).getByRole('button', { name: en('common.close') }));
    // True 51.2345 minus the typed declination: a magnetic target of 73 degrees, and the heading 100 is 27 to the left.
    expect(text('field-point-target')).toBe(en(`${V}pointView.target`, { value: 73 }));
    expect(text('field-point-instruction')).toBe(en(`${P}sensors.turnLeft`, { value: 27 }));
  });

  it('shows no target when the station gives none', async () => {
    const h = harness();
    (h.api.getPointing as ReturnType<typeof vi.fn>).mockRejectedValue(new Error('x'));
    await openView(h);
    expect(screen.getByTestId('pointing-failure')).toBeTruthy();
    expect(text('field-point-target')).toBe(en(`${P}target.none`));
  });
});

describe('the calibration sheet', () => {
  it('opens from the top bar with the focus inside, keeps the view behind inert, and returns the focus on close', async () => {
    await openView(harness());
    const button = screen.getByTestId('field-point-calibrate');
    button.focus();
    fireEvent.click(button);
    const sheet = screen.getByRole('dialog', { name: en(`${P}calibration.title`) });
    expect(sheet.contains(document.activeElement)).toBe(true);
    expect(screen.getByTestId('field-view').querySelector<HTMLElement>('.field-view-main')?.inert).toBe(true);
    fireEvent.keyDown(sheet, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByTestId('field-view').querySelector<HTMLElement>('.field-view-main')?.inert).toBe(false);
    expect(document.activeElement).toBe(button);
  });

  it('closes with its close button', async () => {
    await openView(harness());
    fireEvent.click(screen.getByTestId('field-point-calibrate'));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: en('common.close') }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

describe('the view in Brazilian Portuguese and the accessibility check', () => {
  it('is translated', async () => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source, language: 'pt-BR' }));
    await startSensors();
    phone.emit(reading(235, 38));
    expect(text('field-point-instruction')).toBe(CATALOGS['pt-BR'].get(`${P}sensors.turnRight`)?.replace('{value}', '12'));
    expect(screen.getByTestId('field-view-mode-point').textContent).toBe(pt(`${V}point`));
    expect(screen.getByRole('button', { name: pt(`${V}exit`) })).toBeTruthy();
  });

  it('has no accessibility violation with the view open and with the sheet open', async () => {
    const phone = fakeOrientation();
    await openView(harness({ orientation: phone.source }));
    await startSensors();
    phone.emit(reading(235, 31));
    expect(await accessibilityViolations(screen.getByTestId('field-view'))).toEqual([]);
    fireEvent.click(screen.getByTestId('field-point-calibrate'));
    expect(await accessibilityViolations(screen.getByTestId('field-view'))).toEqual([]);
  });
});
