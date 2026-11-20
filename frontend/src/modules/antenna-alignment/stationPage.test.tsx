// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ConfigDocument, ConfigSaved } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { PermissionsProvider } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { AntennaAlignmentPage } from './AntennaAlignmentPage';
import type { LocationService, StationApi } from './StationPage';
import { EMPTY_STATION, formFromStation, isRegistered, stationFromForm } from './stationModel';

const stored = (station?: Record<string, unknown>, revision = 'r1'): ConfigDocument => ({
  revision,
  restartPending: [],
  settings: { antenna: { station: station ?? {} } },
});

const saved = (revision = 'r2'): ConfigSaved => ({ revision, changedSections: ['antenna'], restartPending: [], warnings: [] });

function harness(initial: ConfigDocument = stored(), outcome: ConfigSaved | Error = saved()) {
  const load = vi.fn<StationApi['getConfig']>(() => Promise.resolve(initial));
  const save = vi.fn<StationApi['saveConfigSection']>(() =>
    outcome instanceof Error ? Promise.reject(outcome) : Promise.resolve(outcome),
  );
  return { api: { getConfig: load, saveConfigSection: save } satisfies StationApi, load, save };
}

const en = (key: string) => CATALOGS.en.get(key) ?? key;
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });

async function open(h: ReturnType<typeof harness>, location?: LocationService | null, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      {location === undefined ? <AntennaAlignmentPage services={h.api} /> : <AntennaAlignmentPage services={h.api} location={location} />}
    </TestProviders>,
  );
  await settle();
}

const type = (label: RegExp, value: string) => {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
};

describe('the station model', () => {
  it('has no station by default and reads a stored one', () => {
    expect(formFromStation(undefined)).toEqual(EMPTY_STATION);
    expect(isRegistered({})).toBe(false);
    expect(isRegistered({ latitude: 1, longitude: 2 })).toBe(true);
    expect(isRegistered({ latitude: 1 })).toBe(false);
    const form = formFromStation({ name: 'Home', latitude: -23.5, longitude: -46.6, altitudeM: 760, altitudeReference: 'ellipsoid' });
    expect(form).toMatchObject({ name: 'Home', latitude: '-23.5', altitude: '760', altitudeReference: 'ellipsoid' });
  });

  it('builds the object the server validates, from decimal or DMS text', () => {
    const result = stationFromForm({
      ...EMPTY_STATION,
      name: ' Home ',
      latitude: '23°30\'0"S',
      longitude: '-46.6',
      altitude: '760,5',
      altitudeReference: 'msl',
    });
    expect(result).toEqual({
      ok: true,
      station: { name: 'Home', latitude: -23.5, longitude: -46.6, altitudeM: 760.5, altitudeReference: 'msl' },
    });
  });

  it('saves an empty form as an empty object and refuses half a location or a wrong value', () => {
    expect(stationFromForm(EMPTY_STATION)).toEqual({ ok: true, station: {} });
    expect(stationFromForm({ ...EMPTY_STATION, latitude: '10' })).toEqual({ ok: false, problems: { longitude: 'required' } });
    expect(stationFromForm({ ...EMPTY_STATION, latitude: '91', longitude: '10' })).toEqual({
      ok: false,
      problems: { latitude: 'invalid' },
    });
    expect(stationFromForm({ ...EMPTY_STATION, altitude: '9001' })).toEqual({ ok: false, problems: { altitude: 'invalid' } });
    expect(stationFromForm({ ...EMPTY_STATION, timeZone: 'Sao Paulo' })).toEqual({ ok: false, problems: { timeZone: 'invalid' } });
    expect(stationFromForm({ ...EMPTY_STATION, name: 'x'.repeat(65) })).toEqual({ ok: false, problems: { name: 'tooLong' } });
  });
});

describe('the Station page', () => {
  it('says that no station is registered and keeps the later pages Not Implemented', async () => {
    await open(harness());
    expect(screen.getByTestId('station-status').textContent).toContain(en('antennaAlignment.station.statusNone'));
    expect(screen.queryByRole('button', { name: en('antennaAlignment.station.clear') })).toBeNull();
    fireEvent.click(screen.getByRole('tab', { name: en('antennaAlignment.tabs.pointing') }));
    expect(screen.getAllByText('Not Implemented').length).toBeGreaterThan(0);
  });

  it('saves the station in the antenna section with the revision it loaded', async () => {
    const h = harness();
    await open(h);
    type(/^Name/, 'Home');
    type(/^Latitude/, '23°30\'0"S');
    type(/^Longitude/, '46°37\'30"W');
    expect(screen.getByTestId('station-dms').textContent).toContain('23°30\'0.000"S');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.station.save') }));
    await settle();
    expect(h.save).toHaveBeenCalledWith('antenna', { station: { name: 'Home', latitude: -23.5, longitude: -46.625 } }, 'r1');
    expect(screen.getByText(en('antennaAlignment.station.saved'))).toBeTruthy();
    expect(screen.getByTestId('station-status').textContent).toContain(en('antennaAlignment.station.statusRegistered'));
  });

  it('shows a wrong value next to its field and sends nothing', async () => {
    const h = harness();
    await open(h);
    type(/^Latitude/, '95');
    type(/^Longitude/, '10');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.station.save') }));
    await settle();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getByText(en('antennaAlignment.station.problemInvalid'))).toBeTruthy();
  });

  it('removes a registered station only after the confirmation', async () => {
    const h = harness(stored({ latitude: -23.5, longitude: -46.6 }));
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.station.clear') }));
    expect(h.save).not.toHaveBeenCalled();
    const buttons = screen.getAllByRole('button', { name: en('antennaAlignment.station.clear') });
    fireEvent.click(buttons[buttons.length - 1] as HTMLElement);
    await settle();
    expect(h.save).toHaveBeenCalledWith('antenna', { station: {} }, 'r1');
  });

  it('reports a conflict without saving over the other change', async () => {
    const conflict = new ApiClientError({ kind: 'api', status: 412, code: 'api.conflict', errorClass: 'conflict', message: 'changed' });
    const h = harness(stored(), conflict);
    await open(h);
    type(/^Latitude/, '10');
    type(/^Longitude/, '10');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.station.save') }));
    await settle();
    expect(screen.getByText(en('antennaAlignment.station.conflictTitle'))).toBeTruthy();
  });

  it('fills the form from the browser only when the button is pressed', async () => {
    const getCurrentPosition = vi.fn<LocationService['getCurrentPosition']>((success) => {
      success({ coords: { latitude: -23.5501234567, longitude: -46.6, altitude: 760.4 } });
    });
    const h = harness();
    await open(h, { getCurrentPosition });
    expect(getCurrentPosition).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: new RegExp(en('antennaAlignment.station.locate')) }));
    await settle();
    expect(getCurrentPosition).toHaveBeenCalledTimes(1);
    expect(screen.getByLabelText<HTMLInputElement>(/^Latitude/).value).toBe('-23.550123');
    expect(screen.getByLabelText<HTMLInputElement>(/^Altitude \(m\)/).value).toBe('760');
    expect(h.save).not.toHaveBeenCalled();
  });

  it('says so when the browser refuses or has no location service', async () => {
    const denied: LocationService = { getCurrentPosition: (_success, failure) => { failure(); } };
    await open(harness(), denied);
    fireEvent.click(screen.getByRole('button', { name: new RegExp(en('antennaAlignment.station.locate')) }));
    await settle();
    expect(screen.getByText(en('antennaAlignment.station.locateDenied'))).toBeTruthy();
  });

  it('is available in Brazilian Portuguese', async () => {
    await open(harness(), null, 'pt-BR');
    expect(screen.getByRole('button', { name: pt('antennaAlignment.station.save') })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: new RegExp(pt('antennaAlignment.station.locate')) }));
    expect(screen.getByText(pt('antennaAlignment.station.locateUnsupported'))).toBeTruthy();
  });

  it('has no accessibility violation in either theme', async () => {
    const h = harness(stored({ latitude: -23.5, longitude: -46.6 }));
    await expectAccessibleInBothThemes(
      <TestProviders>
        <AntennaAlignmentPage services={h.api} location={null} />
      </TestProviders>,
    );
  });
});

describe('the station screen permissions', () => {
  it('shows the stored station without the save button to a user without config.change', async () => {
    const h = harness();
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['antenna.view'])}>
          <AntennaAlignmentPage services={h.api} />
        </PermissionsProvider>
      </TestProviders>,
    );
    await settle();
    expect(screen.queryByRole('button', { name: en('antennaAlignment.station.save') })).toBeNull();
  });
});
