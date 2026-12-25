// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { PipelineSummary } from '../../api/types';
import en from '../../i18n/locales/en.json';
import pt from '../../i18n/locales/pt-BR.json';
import { SYMBOLS_PER_FRAME } from '../../modules/antenna-alignment/fieldQuality';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import type { SimpleSignal } from '../reception';
import { StationContext, type Station } from '../useStation';
import { AlignPage } from './AlignPage';
import { AntennaPage } from './AntennaPage';
import { NO_LEVEL, type SignalLevel } from './level';
import { PhonePage } from './PhonePage';

const TARGET = { azimuth: 313, elevation: 48 };
const DECLINATION = -22;

interface Options {
  readonly path: string;
  readonly declination?: number | null;
  readonly place?: boolean;
  readonly satellite?: boolean;
  readonly corrections?: number | null;
  readonly connected?: boolean;
  readonly signal?: SimpleSignal;
  readonly level?: SignalLevel;
  readonly language?: 'en' | 'pt-BR';
  readonly phonePort?: number;
}

function open({ path, declination = DECLINATION, place = true, satellite = true, corrections = 404, connected = false, signal = 'good', level = NO_LEVEL, language = 'en', phonePort }: Options) {
  const known = { declination, corrections };
  const api = {
    getConfig: () => Promise.resolve({ revision: 'r', restartPending: [], settings: { antenna: { station: place ? { latitude: -23.55, longitude: -46.63 } : {} } } }),
    getPointing: () =>
      place && satellite
        ? Promise.resolve({
            satellite: { id: 'goes-19', name: 'GOES-19 (GOES-East)' },
            azimuth: { defined: true, trueDeg: 313.2, magneticDeg: null },
            elevation: { usedDeg: 48.1 },
            magneticDeclination: known.declination === null ? null : { deg: known.declination, source: 'model' },
          })
        : Promise.reject(new ApiClientError({ kind: 'api', code: place ? 'pointing.no_target' : 'pointing.station_not_registered', message: '', status: 409 })),
    getAlignmentSignal: () =>
      Promise.resolve({
        minIntervalMs: 5,
        decoder: {
          state: 'available',
          channelErrorRatePercent: { value: known.corrections === null ? null : (100 * known.corrections) / SYMBOLS_PER_FRAME },
          signalLevelDbfs: { value: null },
          framesSynchronized: { value: null, sampledAt: null },
          syncLosses: { value: null },
        },
        spectrum: { state: 'noDevice' },
      }),
    getStationCertificate: () => Promise.resolve({ https: 'off' as const, phonePort: phonePort ?? null }),
    getAlignmentPhone: () => Promise.resolve({ connected }),
    sayPhoneIsAligning: vi.fn(() => Promise.resolve(null)),
    updateMagneticModel: vi.fn(() => {
      known.declination = DECLINATION;
      return Promise.resolve({});
    }),
  };
  const station = {
    services: { api },
    pipelines: { status: 'ready' },
    reception: { name: 'a', satellite: 'goes-19', state: { name: 'Running' } } as PipelineSummary,
    signal,
    level,
  } as unknown as Station;
  const router = createMemoryRouter(
    [
      { path: '/simple/antenna', element: <AntennaPage /> },
      { path: '/simple/antenna/align', element: <AlignPage /> },
      { path: '/simple/antenna/phone', element: <PhonePage /> },
      { path: '*', element: <p>elsewhere</p> },
    ],
    { initialEntries: [path] },
  );
  render(
    <TestProviders language={language}>
      <StationContext.Provider value={station}>
        <div className="sm-app">
          <RouterProvider router={router} />
        </div>
      </StationContext.Provider>
    </TestProviders>,
  );
  return { api, router, known };
}

let clock = 0;
/** The phone, flat on its back, turned to a bearing of its compass and raised. */
function hold(compass: number, tilt: number) {
  act(() => {
    // The readings are smoothed: the same one until it settles.
    for (let index = 0; index < 60; index += 1) {
      clock += 200;
      window.dispatchEvent(Object.assign(new Event('deviceorientationabsolute'), { alpha: (360 - compass) % 360, beta: tilt, gamma: 0 }));
    }
  });
}
const compassAt = (trueBearing: number) => trueBearing - DECLINATION;
const title = () => screen.getByRole('heading', { level: 1 });
const current = () => document.querySelector('[aria-current="step"]')?.textContent;
const press = (name: string) => {
  fireEvent.click(screen.getByRole('button', { name }));
};

beforeEach(() => {
  clock = 1_000_000;
  vi.spyOn(Date, 'now').mockImplementation(() => clock);
  vi.stubGlobal('DeviceOrientationEvent', () => undefined);
  vi.stubGlobal('isSecureContext', true);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function start() {
  await screen.findByRole('heading', { level: 1, name: 'Rest the phone on the arm of the antenna' });
  press('Start');
  expect(await screen.findByText('Reading the sensors')).toBeInTheDocument();
}

describe('the phone at the antenna', () => {
  it('changes the step only when the person presses, whatever the sensors read', async () => {
    const { router, api } = open({ path: '/simple/antenna/phone' });
    await start();
    hold(compassAt(TARGET.azimuth - 12), 43);
    expect(title()).toHaveTextContent('Turn right 12°');
    hold(compassAt(TARGET.azimuth + 30), 43);
    expect(title()).toHaveTextContent('Turn left 30°');
    // Direction and height become right by themselves: the words change, the step does not.
    hold(compassAt(TARGET.azimuth), TARGET.elevation);
    expect(title()).toHaveTextContent('Direction right');
    expect(current()).toBe('1 Direction');
    hold(compassAt(TARGET.azimuth + 40), 10);
    expect(current()).toBe('1 Direction');

    hold(compassAt(TARGET.azimuth), 43);
    press('Continue to the height');
    expect(title()).toHaveTextContent('Raise 5°');
    expect(title()).toHaveFocus();
    // The antenna turned while it was raised: the page says so and stays.
    hold(compassAt(TARGET.azimuth - 9), 43);
    expect(screen.getByText('The direction moved: go back 9° to the right.')).toBeInTheDocument();
    expect(current()).toBe('2 Height');
    hold(compassAt(TARGET.azimuth), 60);
    expect(title()).toHaveTextContent('Lower 12°');
    hold(compassAt(TARGET.azimuth), TARGET.elevation);
    expect(title()).toHaveTextContent('Height right');
    expect(current()).toBe('2 Height');
    press('Back to the direction');
    expect(current()).toBe('1 Direction');
    press('Continue to the height');
    press('Continue to the signal');
    expect(await screen.findByText('Good')).toBeInTheDocument();
    hold(compassAt(TARGET.azimuth + 90), 0);
    expect(current()).toBe('3 Signal');
    expect(api.sayPhoneIsAligning).toHaveBeenCalled();
    press('Done, it is good');
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple/antenna');
    });
  });

  it('shows the strength, the corrections and the best so far', async () => {
    const { known } = open({ path: '/simple/antenna/phone', corrections: 404 });
    vi.stubGlobal('DeviceOrientationEvent', undefined);
    await screen.findByText('The top of the phone points the same way as the antenna.');
    press('Start');
    hold(compassAt(TARGET.azimuth), TARGET.elevation);
    press('Continue to the height');
    press('Continue to the signal');
    await waitFor(() => {
      expect(document.querySelector('.sm-percent')).toHaveTextContent('84%');
    });
    expect(screen.getByText('Good')).toBeInTheDocument();
    expect(screen.getByText('404')).toBeInTheDocument();
    known.corrections = 1_278;
    expect(await screen.findByText('Weak')).toBeInTheDocument();
    expect(screen.getByText('1278')).toBeInTheDocument();
    expect(screen.getByText('best so far: 84%')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Finish anyway' })).toBeInTheDocument();
    known.corrections = null;
    expect(await screen.findByText('No signal')).toBeInTheDocument();
    expect(screen.getByText('--')).toBeInTheDocument();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('says what to do by hand without sensors, by their reason', async () => {
    vi.stubGlobal('DeviceOrientationEvent', undefined);
    const first = open({ path: '/simple/antenna/phone' });
    await screen.findByText('The top of the phone points the same way as the antenna.');
    press('Start');
    expect(title()).toHaveTextContent('This phone has no compass');
    expect(screen.getByText(/Turn the antenna to the/)).toHaveTextContent('Turn the antenna to the north-west and tilt it 48 degrees up: halfway between the horizon and the top of the sky.');
    press('See the signal strength');
    expect(current()).toBe('3 Signal');
    first.router.dispose();
  });

  it('says when the browser blocked the sensors', async () => {
    vi.stubGlobal('isSecureContext', false);
    open({ path: '/simple/antenna/phone' });
    await screen.findByText('The top of the phone points the same way as the antenna.');
    press('Start');
    expect(title()).toHaveTextContent('The browser blocked the sensors');
  });

  it('offers the address where the compass works, keeping the first run', async () => {
    vi.stubGlobal('isSecureContext', false);
    open({ path: '/simple/antenna/phone?first=1', phonePort: 8791 });
    await screen.findByText('The top of the phone points the same way as the antenna.');
    press('Start');
    expect(await screen.findByRole('link', { name: 'Use the compass' })).toHaveAttribute('href', `https://${window.location.hostname}:8791/simple/antenna/phone?first=1`);
    expect(screen.getByRole('button', { name: 'See the signal strength' })).not.toHaveClass('sm-primary');
  });

  it('says when the sensors were not allowed', async () => {
    vi.stubGlobal('DeviceOrientationEvent', Object.assign(() => undefined, { requestPermission: () => Promise.resolve('denied') }));
    open({ path: '/simple/antenna/phone' });
    await screen.findByText('The top of the phone points the same way as the antenna.');
    press('Start');
    expect(await screen.findByText('The use of the sensors was not allowed')).toBeInTheDocument();
  });

  it('does not trust a compass that is not measured from north', async () => {
    open({ path: '/simple/antenna/phone' });
    await start();
    act(() => {
      clock += 200;
      window.dispatchEvent(Object.assign(new Event('deviceorientation'), { alpha: 0, beta: 0, gamma: 0, absolute: false }));
    });
    expect(title()).toHaveTextContent('This phone has no compass');
  });

  it('does not use the compass before its correction, which it gets only when asked', async () => {
    const { api } = open({ path: '/simple/antenna/phone', declination: null });
    expect(await screen.findByText('The compass still needs its correction')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start' })).toBeNull();
    expect(api.updateMagneticModel).not.toHaveBeenCalled();
    press('Get the correction');
    expect(await screen.findByRole('button', { name: 'Start' })).toBeInTheDocument();
  });
});

describe('the alignment on the computer', () => {
  it('opens the phone by a code, or goes on without it', async () => {
    const { router } = open({ path: '/simple/antenna/align' });
    // The tests run on an address that only this computer understands.
    expect(await screen.findByText('The phone cannot open this address')).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: 'QR code' })).toBeNull();
    const details = screen.getByText('Continue without the phone').closest('details');
    if (details === null) throw new Error('no details');
    details.open = true;
    fireEvent(details, new Event('toggle'));
    expect(await screen.findByText('Turn to the north-west')).toBeInTheDocument();
    expect(screen.getByText('On an ordinary compass: 335 degrees.')).toBeInTheDocument();
    expect(screen.getByText('Tilt 48 degrees up')).toBeInTheDocument();
    expect(await screen.findByText('Signal strength: good, 84%')).toBeInTheDocument();
    expect(await accessibilityViolations(document.body)).toEqual([]);
    fireEvent.click(screen.getByRole('link', { name: 'It is aligned' }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple/antenna');
    });
  });

  it('follows the phone while it is open', async () => {
    open({ path: '/simple/antenna/align?first=1', connected: true });
    expect(await screen.findByText('Phone connected')).toBeInTheDocument();
    expect(screen.getByText('Step 4 of 5')).toBeInTheDocument();
    expect(await screen.findByText('Signal strength: good, 84%')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Do it later' })).toHaveAttribute('href', '/simple/first-picture?later=1');
  });

  it('asks for the place first', async () => {
    const { router } = open({ path: '/simple/antenna/align', place: false });
    fireEvent.click(await screen.findByRole('link', { name: 'Set the location' }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/simple/settings');
    });
    expect(router.state.location.state).toEqual({ ask: 'place' });
  });
});

describe('without a satellite', () => {
  it.each(['/simple/antenna/align', '/simple/antenna/phone'])('asks for the satellite, not for the place: %s', async (path) => {
    open({ path, satellite: false });
    expect(await screen.findByRole('link', { name: 'Choose the satellite' })).toHaveAttribute('href', '/simple/setup');
    expect(screen.queryByText('Your location is missing')).toBeNull();
  });
});

describe('the Antenna screen', () => {
  it('says how the signal is and where the antenna should point', async () => {
    open({ path: '/simple/antenna', level: { percent: 84, corrections: 404, word: 'good' } });
    expect(title()).toHaveTextContent('Good signal');
    expect(screen.getByText('404')).toBeInTheDocument();
    expect(await screen.findByText('To the north-west, halfway between the horizon and the top of the sky. That is where GOES-19 is.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Align again' })).toHaveAttribute('href', '/simple/antenna/align');
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('says what to look at without a signal, and does not offer the alignment without the receiver', () => {
    open({ path: '/simple/antenna', signal: 'none' });
    expect(screen.getByText('What to look at first')).toBeInTheDocument();
    expect(screen.getByText('--')).toBeInTheDocument();
  });

  it('does not offer the alignment without the receiver', () => {
    open({ path: '/simple/antenna', signal: 'unplugged' });
    expect(screen.queryByRole('link', { name: 'Align again' })).toBeNull();
  });
});

it('uses no word that the Simple mode leaves out', () => {
  const words = JSON.stringify([en.simpleApp.align, en.simpleApp.antennaPage, pt.simpleApp.align, pt.simpleApp.antennaPage]);
  expect(words).not.toMatch(/azimut|elevation|elevação|declina|\bSNR\b|\bdB|pipeline|decoder|decodificador|magnetic|magnétic/i);
});
