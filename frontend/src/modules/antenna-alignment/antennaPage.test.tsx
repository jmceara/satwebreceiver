// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ConfigDocument, ConfigSaved } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { AntennaAlignmentPage } from './AntennaAlignmentPage';
import type { AntennaApi } from './AntennaPage';
import {
  EMPTY_ANTENNA,
  antennaFromForm,
  estimateBeamwidthDeg,
  fieldOfPath,
  formFromAntenna,
  isRegistered,
} from './antennaModel';

const stored = (antenna?: Record<string, unknown>, revision = 'r1'): ConfigDocument => ({
  revision,
  restartPending: [],
  settings: { antenna: { station: { name: 'Home' }, antenna: antenna ?? {} } },
});

const saved = (revision = 'r2'): ConfigSaved => ({ revision, changedSections: ['antenna'], restartPending: [], warnings: [] });

function harness(initial: ConfigDocument = stored(), outcome: ConfigSaved | Error = saved()) {
  const load = vi.fn<AntennaApi['getConfig']>(() => Promise.resolve(initial));
  const save = vi.fn<AntennaApi['saveConfigSection']>(() =>
    outcome instanceof Error ? Promise.reject(outcome) : Promise.resolve(outcome),
  );
  return { api: { getConfig: load, saveConfigSection: save } satisfies AntennaApi, load, save };
}

const en = (key: string) => CATALOGS.en.get(key) ?? key;
const pt = (key: string) => CATALOGS['pt-BR'].get(key) ?? key;

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <AntennaAlignmentPage services={h.api} location={null} />
    </TestProviders>,
  );
  fireEvent.click(screen.getByRole('tab', { name: (language === 'pt-BR' ? pt : en)('antennaAlignment.tabs.antenna') }));
  await settle();
}

const type = (label: string, value: string) => {
  fireEvent.change(screen.getByLabelText(new RegExp(label.replace(/[()]/gu, '\\$&'), 'u')), { target: { value } });
};

describe('the beamwidth estimate', () => {
  it('is 70 wavelengths over the diameter, in degrees', () => {
    // 1694.1 MHz is 0.17696 m: a 1.2 m dish gives about 10.3 degrees.
    expect(estimateBeamwidthDeg(1.2, 1694.1)).toBeCloseTo(10.32, 1);
    // Twice the diameter, half the beamwidth; twice the frequency, half the beamwidth.
    const base = estimateBeamwidthDeg(1.2, 1694.1) ?? Number.NaN;
    expect(estimateBeamwidthDeg(2.4, 1694.1)).toBeCloseTo(base / 2, 9);
    expect(estimateBeamwidthDeg(1.2, 3388.2)).toBeCloseTo(base / 2, 9);
  });

  it('gives nothing for an input that is not a positive number', () => {
    for (const [d, f] of [[0, 1694], [-1, 1694], [1, 0], [Number.NaN, 1694], [1, Number.POSITIVE_INFINITY]] as const) {
      expect(estimateBeamwidthDeg(d, f)).toBeNull();
    }
  });
});

describe('the antenna model', () => {
  it('has nothing by default and reads a stored record', () => {
    expect(formFromAntenna(undefined)).toEqual(EMPTY_ANTENNA);
    expect(isRegistered({})).toBe(false);
    expect(isRegistered({ type: 'dish' })).toBe(true);
    expect(
      formFromAntenna({ type: 'dish', diameterM: 1.2, polarization: 'linear', mount: 'azEl', frontEnd: [{ kind: 'lna', description: 'x' }, { kind: 'bad' }] }),
    ).toMatchObject({
      type: 'dish',
      diameter: '1.2',
      polarization: 'linear',
      mount: 'azEl',
      frontEnd: [{ kind: 'lna', description: 'x' }, { kind: 'other', description: '' }],
    });
  });

  it('builds the object the server validates and saves an empty form as an empty object', () => {
    expect(antennaFromForm(EMPTY_ANTENNA)).toEqual({ ok: true, antenna: {} });
    expect(
      antennaFromForm({
        ...EMPTY_ANTENNA,
        type: 'dish',
        diameter: '1,2',
        feed: ' f ',
        polarization: 'rhcp',
        frontEnd: [{ kind: 'lna', description: ' ' }, { kind: 'cable', description: 'RG6' }],
      }),
    ).toEqual({
      ok: true,
      antenna: { type: 'dish', diameterM: 1.2, feed: 'f', polarization: 'rhcp', frontEnd: [{ kind: 'lna' }, { kind: 'cable', description: 'RG6' }] },
    });
  });

  it('refuses a wrong dimension, long texts and a long chain', () => {
    expect(antennaFromForm({ ...EMPTY_ANTENNA, diameter: '0' })).toEqual({ ok: false, problems: { diameter: 'invalid' } });
    expect(antennaFromForm({ ...EMPTY_ANTENNA, width: '31', height: 'x' })).toEqual({
      ok: false,
      problems: { width: 'invalid', height: 'invalid' },
    });
    expect(antennaFromForm({ ...EMPTY_ANTENNA, feed: 'x'.repeat(65), notes: 'y'.repeat(501) })).toEqual({
      ok: false,
      problems: { feed: 'tooLong', notes: 'tooLong' },
    });
    const many = Array.from({ length: 13 }, () => ({ kind: 'lna' as const, description: '' }));
    expect(antennaFromForm({ ...EMPTY_ANTENNA, frontEnd: many })).toEqual({ ok: false, problems: { frontEnd: 'tooMany' } });
  });

  it('maps the paths of the server to fields', () => {
    expect(fieldOfPath('antenna.antenna.diameterM')).toBe('diameter');
    expect(fieldOfPath('antenna.antenna.frontEnd.2.kind')).toBe('frontEnd');
    expect(fieldOfPath('antenna.antenna.type')).toBeNull();
  });
});

describe('the Antenna page', () => {
  it('says that no antenna is registered and shows no beamwidth', async () => {
    await open(harness());
    expect(screen.getByTestId('antenna-status').textContent).toContain(en('antennaAlignment.antenna.statusNone'));
    expect(screen.queryByTestId('beamwidth-value')).toBeNull();
    expect(screen.getByText(en('antennaAlignment.antenna.beamwidthNeedsDish'))).toBeTruthy();
  });

  it('shows the beamwidth as an estimate for a dish and follows the frequency', async () => {
    await open(harness(stored({ type: 'dish', diameterM: 1.2 })));
    const value = screen.getByTestId('beamwidth-value');
    expect(value.textContent).toContain('10.3');
    expect(value.textContent).toContain(en('antennaAlignment.antenna.estimate'));
    type(en('antennaAlignment.antenna.beamwidthFrequency'), '3388.2');
    expect(screen.getByTestId('beamwidth-value').textContent).toContain('5.2');
    type(en('antennaAlignment.antenna.type'), 'grid');
    expect(screen.queryByTestId('beamwidth-value')).toBeNull();
  });

  it('saves the antenna and keeps the station of the section, with the revision it loaded', async () => {
    const h = harness();
    await open(h);
    type(en('antennaAlignment.antenna.type'), 'dish');
    type(en('antennaAlignment.antenna.diameter'), '1.2');
    type(en('antennaAlignment.antenna.polarization'), 'linear');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.antenna.frontEndAdd') }));
    type(en('antennaAlignment.antenna.frontEndDescription').replace('{n}', '1'), 'SAWbird');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.antenna.save') }));
    await settle();
    expect(h.save).toHaveBeenCalledWith(
      'antenna',
      {
        station: { name: 'Home' },
        antenna: { type: 'dish', diameterM: 1.2, polarization: 'linear', frontEnd: [{ kind: 'lna', description: 'SAWbird' }] },
      },
      'r1',
    );
    expect(screen.getByText(en('antennaAlignment.antenna.saved'))).toBeTruthy();
    expect(screen.getByTestId('antenna-status').textContent).toContain(en('antennaAlignment.antenna.statusRegistered'));
  });

  it('shows a mistake at its field without a request', async () => {
    const h = harness();
    await open(h);
    type(en('antennaAlignment.antenna.diameter'), '99');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.antenna.save') }));
    await settle();
    expect(h.save).not.toHaveBeenCalled();
    expect(screen.getByText(en('antennaAlignment.antenna.problemInvalid'))).toBeTruthy();
  });

  it('shows a problem the server reports at its field', async () => {
    const error = new ApiClientError({
      kind: 'api',
      status: 422,
      code: 'api.invalid_input',
      errorClass: 'invalid_input',
      message: 'invalid',
      fields: [{ field: 'antenna.antenna.diameterM', code: 'config.out_of_range', message: 'out of range' }],
    });
    const h = harness(stored(), error);
    await open(h);
    type(en('antennaAlignment.antenna.diameter'), '1');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.antenna.save') }));
    await settle();
    expect(screen.getByText(en('antennaAlignment.antenna.saveFailed'))).toBeTruthy();
    expect(screen.getAllByRole('alert').length).toBeGreaterThan(0);
  });

  it('asks to reload after a conflict', async () => {
    const h = harness(stored(), new ApiClientError({ kind: 'api', status: 412, code: 'api.conflict', errorClass: 'conflict', message: 'changed' }));
    await open(h);
    type(en('antennaAlignment.antenna.feed'), 'x');
    fireEvent.click(screen.getByRole('button', { name: en('antennaAlignment.antenna.save') }));
    await settle();
    expect(screen.getByText(en('antennaAlignment.antenna.conflictTitle'))).toBeTruthy();
  });

  it('is in Brazilian Portuguese', async () => {
    const h = harness(stored({ type: 'dish', diameterM: 1.2 }));
    await open(h, 'pt-BR');
    expect(screen.getByRole('button', { name: pt('antennaAlignment.antenna.save') })).toBeTruthy();
    expect(screen.getByTestId('beamwidth-value').textContent).toContain(pt('antennaAlignment.antenna.estimate'));
  });

  it('has no accessibility violation in either theme', async () => {
    const h = harness(stored({ type: 'dish', diameterM: 1.2, frontEnd: [{ kind: 'lna' }] }));
    await expectAccessibleInBothThemes(
      <TestProviders>
        <AntennaAlignmentPage services={h.api} location={null} />
      </TestProviders>,
    );
  });
});
