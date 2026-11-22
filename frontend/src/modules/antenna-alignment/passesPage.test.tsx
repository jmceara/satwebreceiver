// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { passQueryString } from '../../api/client';
import { ApiClientError } from '../../api/errors';
import { isPassPrediction } from '../../api/guards';
import type { Pass, PassPoint, PassPrediction } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { PassesPage, type PassesApi } from './PassesPage';
import {
  SKY_CENTRE,
  SKY_RADIUS,
  clockText,
  maskElevationAt,
  maskPath,
  minElevationOf,
  minutesAndSeconds,
  nextPass,
  passesQuery,
  passesTabForError,
  skyPath,
  skyPoint,
} from './passesModel';

const en = (key: string, params: Record<string, string | number> = {}) =>
  Object.entries(params).reduce((text, [k, v]) => text.replace(`{${k}}`, String(v)), CATALOGS.en.get(key) ?? key);
const KEY = 'antennaAlignment.passes.';

const point = (time: string, azimuthDeg: number | null, elevationDeg: number, dopplerHz: number | null = null): PassPoint => ({
  time,
  azimuthDeg,
  elevationDeg,
  rangeKm: 2000,
  rangeRateKmS: 0,
  dopplerHz,
});

function pass(satelliteId: string, rise: string, set: string, maxElevationDeg: number, doppler = false): Pass {
  const middle = new Date((Date.parse(rise) + Date.parse(set)) / 2).toISOString();
  return {
    satelliteId,
    rise: point(rise, 200, 0, doppler ? 3100 : null),
    culmination: point(middle, 270, maxElevationDeg, doppler ? 0 : null),
    set: point(set, 340, 0, doppler ? -3100 : null),
    maxElevationDeg,
    durationSeconds: (Date.parse(set) - Date.parse(rise)) / 1000,
    direction: 'northbound',
    startsBeforeWindow: false,
    endsAfterWindow: false,
    path: [point(rise, 200, 0), point(middle, 270, maxElevationDeg), point(set, 340, 0)],
  };
}

/** A recorded shape of `GET /api/v1/antenna/passes`. */
const PREDICTION: PassPrediction = {
  estimate: true,
  from: '2026-11-22T12:00:00.000Z',
  to: '2026-11-24T12:00:00.000Z',
  hours: 48,
  minElevationDeg: 5,
  horizonMask: [
    { azimuthDeg: 0, elevationDeg: 10 },
    { azimuthDeg: 180, elevationDeg: 20 },
  ],
  refraction: false,
  frequencyHz: null,
  satellites: [
    {
      id: 'noaa-19',
      name: 'NOAA 19',
      kind: 'operator',
      orbit: 'other',
      noradId: 33591,
      status: 'predicted',
      positionSource: 'orbital',
      elements: {
        noradId: 33591,
        epoch: '2026-11-22T00:00:00.000Z',
        ageSeconds: 3 * 3600,
        ageState: 'fresh',
        warnAfterDays: 7,
        source: 'upload',
        fetchedAt: '2026-11-22T01:00:00.000Z',
      },
      passCount: 2,
      elevationDeg: null,
      warnings: [],
    },
    {
      id: 'meteor',
      name: 'Meteor M2-4',
      kind: 'operator',
      orbit: 'other',
      noradId: 59051,
      status: 'predicted',
      positionSource: 'orbital',
      elements: {
        noradId: 59051,
        epoch: '2026-11-10T00:00:00.000Z',
        ageSeconds: 12 * 86_400,
        ageState: 'warning',
        warnAfterDays: 7,
        source: 'upload',
        fetchedAt: '2026-11-10T01:00:00.000Z',
      },
      passCount: 1,
      elevationDeg: null,
      warnings: ['passes.elements_old'],
    },
    {
      id: 'goes-19',
      name: 'GOES-19',
      kind: 'builtin',
      orbit: 'geostationary',
      noradId: 60133,
      status: 'alwaysVisible',
      positionSource: 'nominal',
      elements: null,
      passCount: 0,
      elevationDeg: 40,
      warnings: [],
    },
    {
      id: 'leo-x',
      name: 'LEO X',
      kind: 'operator',
      orbit: 'other',
      noradId: 1,
      status: 'noElements',
      positionSource: null,
      elements: null,
      passCount: 0,
      elevationDeg: null,
      warnings: [],
    },
  ],
  passes: [
    pass('noaa-19', '2026-11-22T13:00:00.000Z', '2026-11-22T13:12:30.000Z', 45.25),
    pass('meteor', '2026-11-22T15:00:00.000Z', '2026-11-22T15:10:00.000Z', 12.5),
    pass('noaa-19', '2026-11-23T01:00:00.000Z', '2026-11-23T01:14:00.000Z', 80),
  ],
  truncated: false,
};

/** "Now" for the countdown: 30 minutes before the first rise. */
const NOW = Date.parse('2026-11-22T12:30:00.000Z');

function harness(answer: PassPrediction | Error | ((query: Parameters<PassesApi['getPasses']>[0]) => PassPrediction) = PREDICTION) {
  const getPasses = vi.fn<PassesApi['getPasses']>((query) => {
    const value = typeof answer === 'function' ? answer(query) : answer;
    return value instanceof Error ? Promise.reject(value) : Promise.resolve(value);
  });
  return { api: { getPasses }, getPasses };
}

const settle = () =>
  act(async () => {
    for (let index = 0; index < 8; index += 1) await Promise.resolve();
  });

async function open(h: ReturnType<typeof harness>, onOpenTab?: (tab: string) => void) {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'Date'] });
  vi.setSystemTime(NOW);
  const view = render(
    <TestProviders>
      <PassesPage api={h.api} onOpenTab={onOpenTab} />
    </TestProviders>,
  );
  await settle();
  return view;
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('the passes model', () => {
  it('reads the minimum elevation and builds the query', () => {
    expect(minElevationOf('')).toBeUndefined();
    expect(minElevationOf(' 10 ')).toBe(10);
    expect(minElevationOf('7,5')).toBe(7.5);
    expect(minElevationOf('91')).toBeNull();
    expect(minElevationOf('-1')).toBeNull();
    expect(minElevationOf('ten')).toBeNull();
    expect(passesQuery('', undefined, null)).toEqual({});
    expect(passesQuery('noaa-19', 10, 137.1e6)).toEqual({ satellites: ['noaa-19'], minElevation: 10, frequencyHz: 137.1e6 });
    expect(passQueryString(undefined)).toBe('');
    expect(passQueryString({ satellites: ['a b', 'c'], from: '2026-11-22T12:00:00Z', hours: 6, minElevation: 10, frequencyHz: 137_100_000 })).toBe(
      '?satellite=a%20b&satellite=c&from=2026-11-22T12%3A00%3A00Z&hours=6&minElevation=10&frequencyHz=137100000',
    );
    expect(passesTabForError('passes.station_not_registered')).toBe('station');
    expect(passesTabForError('passes.invalid_query')).toBeNull();
  });

  it('finds the pass in progress or the next one and writes the countdown', () => {
    expect(nextPass(PREDICTION.passes, NOW)).toMatchObject({ kind: 'next', seconds: 1800, pass: { satelliteId: 'noaa-19' } });
    const during = Date.parse('2026-11-22T13:02:30.000Z');
    expect(nextPass(PREDICTION.passes, during)).toMatchObject({ kind: 'now', seconds: 600 });
    expect(nextPass(PREDICTION.passes, Date.parse('2026-11-24T00:00:00.000Z'))).toEqual({ kind: 'none' });
    expect(clockText(1800)).toBe('0:30:00');
    expect(clockText(90_061)).toBe('1 d 1:01:01');
    expect(clockText(-5)).toBe('0:00:00');
    expect(minutesAndSeconds(750)).toEqual({ minutes: 12, seconds: 30 });
  });

  it('places the sky on a polar plot: zenith in the centre, horizon on the circle, north up, east right', () => {
    expect(skyPoint(0, 90)).toEqual(SKY_CENTRE);
    expect(skyPoint(0, 0)).toEqual({ x: SKY_CENTRE.x, y: SKY_CENTRE.y - SKY_RADIUS });
    expect(skyPoint(90, 0)).toEqual({ x: SKY_CENTRE.x + SKY_RADIUS, y: SKY_CENTRE.y });
    expect(skyPoint(180, 45)).toEqual({ x: SKY_CENTRE.x, y: SKY_CENTRE.y + SKY_RADIUS / 2 });
    // Below the horizon is drawn on it.
    expect(skyPoint(270, -5)).toEqual({ x: SKY_CENTRE.x - SKY_RADIUS, y: SKY_CENTRE.y });
    expect(skyPath([{ azimuthDeg: 0, elevationDeg: 0 }, { azimuthDeg: null, elevationDeg: 90 }, { azimuthDeg: 90, elevationDeg: 0 }])).toBe(
      'M130 30 L230 130',
    );
  });

  it('interpolates the horizon mask around the circle as the server does', () => {
    const mask = [
      { azimuthDeg: 350, elevationDeg: 10 },
      { azimuthDeg: 10, elevationDeg: 20 },
      { azimuthDeg: 90, elevationDeg: 0 },
    ];
    expect(maskElevationAt(mask, 0)).toBeCloseTo(15, 9);
    expect(maskElevationAt(mask, 355)).toBeCloseTo(12.5, 9);
    expect(maskElevationAt(mask, 50)).toBeCloseTo(10, 9);
    expect(maskElevationAt(mask, 220)).toBeCloseTo(5, 9);
    expect(maskElevationAt([{ azimuthDeg: 100, elevationDeg: 7 }], 300)).toBe(7);
    expect(maskElevationAt([], 300)).toBe(0);
    expect(maskPath([])).toBe('');
    expect(maskPath(mask).endsWith(' Z')).toBe(true);
  });

  it('accepts the recorded answer and refuses a broken one', () => {
    expect(isPassPrediction(PREDICTION)).toBe(true);
    expect(isPassPrediction({ ...PREDICTION, estimate: false })).toBe(false);
    expect(isPassPrediction({ ...PREDICTION, passes: [{ ...PREDICTION.passes[0], direction: 'east' }] })).toBe(false);
    expect(isPassPrediction({ ...PREDICTION, satellites: [{ ...PREDICTION.satellites[0], status: 'maybe' }] })).toBe(false);
  });
});

describe('the Passes page', () => {
  it('lists the upcoming passes with their local times and counts down to the next one', async () => {
    const h = harness();
    await open(h);
    expect(h.getPasses).toHaveBeenCalledTimes(1);
    expect(h.getPasses.mock.calls[0]?.[0]).toEqual({});
    const rows = within(screen.getByTestId('passes-table')).getAllByRole('row');
    expect(rows).toHaveLength(4);
    const first = screen.getByTestId('passes-row-0');
    expect(first.textContent).toContain('NOAA 19');
    expect(first.textContent).toContain('45.3°');
    expect(first.textContent).toContain(en(`${KEY}duration`, { minutes: 12, seconds: 30 }));
    expect(first.textContent).toContain('200° → 340°');
    expect(first.textContent).toContain(en(`${KEY}direction.northbound`));
    expect(screen.getByTestId('passes-countdown').textContent).toBe(en(`${KEY}countdownNext`, { name: 'NOAA 19', time: '0:30:00' }));
    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(screen.getByTestId('passes-countdown').textContent).toBe(en(`${KEY}countdownNext`, { name: 'NOAA 19', time: '0:29:55' }));
  });

  it('shows the age of the orbital data of each satellite and warns when it is old', async () => {
    await open(harness());
    expect(screen.getByTestId('passes-satellite-noaa-19').textContent).toContain(en(`${KEY}age`, { age: '3 hours' }));
    const old = screen.getByTestId('passes-satellite-meteor');
    expect(old.textContent).toContain('Warning');
    expect(old.textContent).toContain(en(`${KEY}ageOld`, { age: '12 days', days: 7 }));
    expect(screen.getByTestId('passes-satellite-goes-19').textContent).toContain(en(`${KEY}status.alwaysVisible`));
    expect(screen.getByTestId('passes-satellite-leo-x').textContent).toContain(en(`${KEY}status.noElements`));
    expect(screen.getByTestId('passes-satellite-noaa-19').textContent).toContain('2 passes');
  });

  it('draws the sky path of the chosen pass with its ends, its highest point and the mask', async () => {
    await open(harness());
    const plot = screen.getByTestId('pass-sky-plot');
    const image = within(plot).getByRole('img');
    expect(image.getAttribute('aria-label')).toContain('NOAA 19');
    expect(image.getAttribute('aria-label')).toContain('45.3°');
    for (const shape of ['path', 'rise', 'set', 'culmination', 'mask']) {
      expect(plot.querySelector(`[data-shape="${shape}"]`)).not.toBeNull();
    }
    // Choosing another pass redraws the plot for it.
    const show = within(screen.getByTestId('passes-row-1')).getByRole('button');
    expect(show.getAttribute('aria-pressed')).toBe('false');
    fireEvent.click(show);
    expect(show.getAttribute('aria-pressed')).toBe('true');
    expect(within(screen.getByTestId('pass-sky-plot')).getByRole('img').getAttribute('aria-label')).toContain('Meteor M2-4');
  });

  it('asks again for one satellite, a minimum elevation and a Doppler frequency, and keeps the satellite list', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(screen.getByLabelText(en(`${KEY}satelliteLabel`)), { target: { value: 'noaa-19' } });
    await settle();
    expect(h.getPasses.mock.calls.at(-1)?.[0]).toEqual({ satellites: ['noaa-19'] });
    const minimum = screen.getByLabelText(en(`${KEY}minElevationLabel`), { exact: false });
    fireEvent.change(minimum, { target: { value: '95' } });
    await settle();
    expect(screen.getByText(en(`${KEY}minElevationInvalid`))).toBeTruthy();
    fireEvent.change(minimum, { target: { value: '20' } });
    await settle();
    expect(h.getPasses.mock.calls.at(-1)?.[0]).toEqual({ satellites: ['noaa-19'], minElevation: 20 });
    fireEvent.change(screen.getByLabelText(en(`${KEY}frequencyLabel`), { exact: false }), { target: { value: '137.1' } });
    await settle();
    expect(h.getPasses.mock.calls.at(-1)?.[0]).toEqual({ satellites: ['noaa-19'], minElevation: 20, frequencyHz: 137_100_000 });
    const options = within(screen.getByLabelText(en(`${KEY}satelliteLabel`))).getAllByRole('option');
    expect(options).toHaveLength(5);
  });

  it('shows the Doppler shift when the answer carries one', async () => {
    const withDoppler: PassPrediction = {
      ...PREDICTION,
      frequencyHz: 137_100_000,
      passes: [pass('noaa-19', '2026-11-22T13:00:00.000Z', '2026-11-22T13:12:30.000Z', 45.25, true)],
    };
    await open(harness(withDoppler));
    const facts = screen.getByTestId('passes-facts').textContent;
    expect(facts).toContain(en(`${KEY}facts.doppler`, { value: '+3,100' }));
    expect(facts).toContain(en(`${KEY}facts.doppler`, { value: '-3,100' }));
  });

  it('says when no pass is predicted', async () => {
    await open(harness({ ...PREDICTION, passes: [] }));
    expect(screen.getByText(en(`${KEY}emptyTitle`))).toBeTruthy();
    expect(screen.getByTestId('passes-countdown').textContent).toBe(en(`${KEY}noneInWindow`));
    expect(screen.queryByTestId('pass-sky-plot')).toBeNull();
  });

  it('sends the operator to the Station tab when the station is not registered', async () => {
    const onOpenTab = vi.fn();
    const error = new ApiClientError({
      kind: 'api',
      status: 409,
      code: 'passes.station_not_registered',
      errorClass: 'conflict',
      message: 'English backend text',
      requestId: 'req-1',
    });
    await open(harness(error), onOpenTab);
    expect(screen.getByTestId('passes-failure').textContent).toBe(CATALOGS.en.get('errors.passes.station_not_registered'));
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.pointing.openTab.station') }));
    expect(onOpenTab).toHaveBeenCalledWith('station');
  });

  it('has no automated accessibility violations', async () => {
    const { container } = await open(harness());
    vi.useRealTimers();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});
