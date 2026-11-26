// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import detail from '../../../../tests/data/api/satellite-detail.json';
import selected from '../../../../tests/data/api/satellite-selected.json';
import listSample from '../../../../tests/data/api/satellites-list.json';
import { ApiClientError } from '../../api/errors';
import {
  isSatelliteList,
  isSatelliteProfileView,
  isSatelliteSelected,
} from '../../api/guards';
import type { SatelliteList, SatelliteProfileView, SatelliteSelected } from '../../api/types';
import { PermissionsProvider } from '../../app/permissions';
import { CATALOGS } from '../../i18n/catalog';
import { renderCollectionScreen } from '../../test/collection';
import { TestProviders } from '../../test/providers';
import type { LayoutStyle } from '../../shared/layoutStyle';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { SatelliteManagerPage, type SatelliteApi } from './SatelliteManagerPage';

// The samples are verified by the backend tests (crates/swr-api/tests/satellites.rs).
const LIST = listSample as SatelliteList;
const SELECTED = selected as SatelliteSelected;

function withProfile(change: (view: SatelliteProfileView) => SatelliteProfileView): SatelliteList {
  const [first, ...rest] = LIST.profiles;
  if (first === undefined) throw new Error('the sample has a profile');
  return { ...LIST, profiles: [change(first), ...rest] };
}

interface Harness {
  readonly api: SatelliteApi;
  readonly select: ReturnType<typeof vi.fn<SatelliteApi['selectSatellite']>>;
  readonly load: ReturnType<typeof vi.fn<SatelliteApi['getSatellites']>>;
}

function harness(
  list: SatelliteList = LIST,
  outcome: SatelliteSelected | Error = SELECTED,
): Harness {
  const load = vi.fn<SatelliteApi['getSatellites']>(() => Promise.resolve(list));
  const select = vi.fn<SatelliteApi['selectSatellite']>(() =>
    outcome instanceof Error ? Promise.reject(outcome) : Promise.resolve(outcome),
  );
  return { api: { getSatellites: load, selectSatellite: select }, select, load };
}

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });

async function open(h: Harness, language?: 'pt-BR', path?: string, style?: LayoutStyle) {
  renderCollectionScreen(<SatelliteManagerPage api={h.api} />, 'satellite-manager', { language, path, style });
  await settle();
}

const selectButton = () => screen.getByRole('button', { name: 'Select as active satellite' });

describe('the satellite samples', () => {
  it('are accepted by the guards and refused when a field is wrong', () => {
    expect(isSatelliteList(LIST)).toBe(true);
    expect(isSatelliteProfileView(detail)).toBe(true);
    expect(isSatelliteSelected(SELECTED)).toBe(true);
    expect(isSatelliteList({ ...LIST, revision: 1 })).toBe(false);
    expect(isSatelliteList({ ...LIST, selections: [{ pipelineId: 'default', source: 'guess' }] })).toBe(false);
    expect(isSatelliteList({ ...LIST, skipped: [{ origin: 'a' }] })).toBe(false);
    expect(isSatelliteProfileView({ ...detail, suggested: 'yes' })).toBe(false);
    expect(isSatelliteSelected({ ...SELECTED, status: 'unknown' })).toBe(false);
    const profile = { ...detail.profile, orbit: { type: 'lunar' } };
    expect(isSatelliteProfileView({ ...detail, profile })).toBe(false);
  });
});

describe('the Satellite Manager screen', () => {
  it('lists the profiles with their status, the suggestion and the synthetic marking', async () => {
    await open(harness());
    expect(screen.getByRole('heading', { level: 1, name: 'Satellite Manager' })).toBeInTheDocument();
    const list = screen.getByRole('list', { name: 'Satellite Manager' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(2);
    const first = within(list).getByRole('button', { name: /Example Geostationary 1/ });
    expect(first).toHaveTextContent('Transmitting');
    expect(first).toHaveTextContent('Synthetic Example Agency');
    expect(within(list).getByRole('button', { name: /Silent/u })).toHaveTextContent('Not transmitting');
    // The chosen profile is the first: the suggestion and the synthetic marking are in its header.
    expect(screen.getAllByText('Suggested').length).toBeGreaterThan(0);
    expect(screen.getByText('Synthetic example, not real data')).toBeInTheDocument();
    // Nothing is selected yet: the suggestion is shown as such.
    expect(screen.getByText('Suggestion, not applied until you select it')).toBeInTheDocument();
    expect(screen.getByText('Pipeline default')).toBeInTheDocument();
  });

  it('shows the details with the source and the date of every verified value', async () => {
    await open(harness());
    // Longitude and status in the Overview.
    expect(screen.getAllByText(/Synthetic test data, not a real publication/u).length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText(/Checked on: 2026-01-15/u).length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText('Synthetic Example Agency').length).toBeGreaterThan(0);
    expect(screen.getByText('Geostationary')).toBeInTheDocument();
    expect(screen.getAllByText(/75 degrees/u).length).toBeGreaterThan(0);
    // One block per transmission in the Transmissions section, each with its source and date.
    fireEvent.click(screen.getByRole('tab', { name: 'Transmissions' }));
    const body = document.querySelector('.detail-body') as HTMLElement;
    expect(within(body).getAllByText(/Synthetic test data, not a real publication/u)).toHaveLength(2);
    expect(within(body).getAllByText(/Checked on: 2026-01-15/u)).toHaveLength(2);
    expect(within(body).getByText('1,700 MHz')).toBeInTheDocument();
    expect(within(body).getByText('Right-hand circular')).toBeInTheDocument();
    expect(within(body).getAllByText('example-protocol')).toHaveLength(2);
    expect(within(body).getByText('default-symbol-rate')).toBeInTheDocument();
    expect(within(body).getByText('Protocol default')).toBeInTheDocument();
  });

  it('shows another profile when it is chosen', async () => {
    const second = withProfile((view) => view);
    const other = second.profiles[0];
    if (other === undefined) throw new Error('profile');
    const silent: SatelliteProfileView = {
      ...other,
      suggested: false,
      profile: {
        ...other.profile,
        id: 'silent-1',
        name: 'Silent One',
        status: { ...other.profile.status, value: 'not-transmitting' },
      },
    };
    await open(harness({ ...LIST, profiles: [other, silent] }));
    fireEvent.click(screen.getByRole('button', { name: /Silent One/ }));
    expect(screen.getByRole('heading', { level: 2, name: 'Silent One' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Silent One/ })).toHaveAttribute('aria-current', 'true');
  });

  it('identifies an operator override next to the verified frequency', async () => {
    const overridden = withProfile((view) => ({
      ...view,
      effectiveTransmissions: view.effectiveTransmissions.map((item, index) =>
        index === 0 ? { ...item, frequencyHz: 1_700_123_000, overridden: true } : item,
      ),
    }));
    await open(harness(overridden), undefined, '/satellite-manager/example-geo-1/transmissions');
    const table = document.querySelector('.detail-body') as HTMLElement;
    expect(within(table).getByText('1,700.123 MHz')).toBeInTheDocument();
    expect(within(table).getByText('Operator override')).toBeInTheDocument();
    expect(within(table).getByText(/^Verified: 1,700 MHz/)).toBeInTheDocument();
  });

  it.each(['levels', 'table-panel', 'item-page'] as const)('sets the active satellite from the %s style', async (style) => {
    const h = harness();
    await open(h, undefined, undefined, style);
    const row = screen.getAllByRole('button', { name: /Example Geostationary 1/ })[0] as HTMLElement;
    expect(row.closest('[data-style]')).toHaveAttribute('data-style', style);
    expect(row.closest('tr') ?? row).toHaveTextContent('Transmitting');
    fireEvent.click(row);
    fireEvent.click(selectButton());
    await settle();
    expect(h.select).toHaveBeenCalledWith('default', 'example-geo-1', LIST.revision);
  });

  it('selects the satellite with the revision of the list and reloads', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(selectButton());
    await settle();
    await settle();
    expect(h.select).toHaveBeenCalledWith('default', 'example-geo-1', LIST.revision);
    expect(h.load).toHaveBeenCalledTimes(2);
    expect(screen.getByText('Satellite selected.')).toBeInTheDocument();
    expect(screen.queryByText('This satellite is not transmitting')).toBeNull();
  });

  it('tells that a selected satellite is not transmitting', async () => {
    const h = harness(LIST, { ...SELECTED, status: 'not-transmitting', notTransmitting: true });
    await open(h);
    fireEvent.click(selectButton());
    await settle();
    await settle();
    expect(screen.getByText('This satellite is not transmitting')).toBeInTheDocument();
    expect(screen.getByText(/Its status is "Not transmitting"/u)).toBeInTheDocument();
  });

  it('shows a configured selection as selected and disables selecting it again', async () => {
    const configured: SatelliteList = {
      ...withProfile((view) => ({ ...view, suggested: false, selectedBy: ['default'] })),
      selections: [{ pipelineId: 'default', profileId: 'example-geo-1', source: 'configured', status: 'transmitting', staleProfileId: null }],
    };
    await open(harness(configured));
    expect(screen.getByRole('button', { name: 'Active satellite' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Select as active satellite' })).toBeNull();
    expect(screen.getByText('This is the active satellite of pipeline default.')).toBeInTheDocument();
    expect(screen.getByText('Selected by default')).toBeInTheDocument();
    expect(screen.getAllByText('Active').length).toBeGreaterThan(0);
    // The Receptions section names the pipeline that uses the satellite.
    fireEvent.click(screen.getByRole('tab', { name: 'Receptions' }));
    expect(within(document.querySelector('.detail-body') as HTMLElement).getByText('Pipeline default')).toBeInTheDocument();
  });

  it('reports a stored selection that no profile matches', async () => {
    const stale: SatelliteList = {
      ...LIST,
      selections: [{ pipelineId: 'default', profileId: 'example-geo-1', source: 'suggested', status: 'transmitting', staleProfileId: 'gone-1' }],
    };
    await open(harness(stale));
    expect(screen.getByText('The stored selection "gone-1" is no longer available.')).toBeInTheDocument();
  });

  it('asks to reload when the configuration changed meanwhile', async () => {
    const conflict = new ApiClientError({
      kind: 'api',
      code: 'config.stale_revision',
      message: 'stale',
      status: 409,
      errorClass: 'conflict',
      requestId: 'req-1',
      fields: [],
    });
    const h = harness(LIST, conflict);
    await open(h);
    fireEvent.click(selectButton());
    await settle();
    await settle();
    expect(screen.getByText('The configuration changed meanwhile')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Load the current state' }));
    await settle();
    expect(h.load).toHaveBeenCalledTimes(2);
  });

  it('shows the translated reason when the selection is refused', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'satellite.unknown_profile',
      message: 'The satellite profile does not exist.',
      status: 404,
      errorClass: 'not_found',
      requestId: 'req-2',
      fields: [],
    });
    await open(harness(LIST, refused));
    fireEvent.click(selectButton());
    await settle();
    await settle();
    expect(screen.getByText('The satellite could not be selected.')).toBeInTheDocument();
    expect(screen.getByText('That satellite profile does not exist.')).toBeInTheDocument();
  });

  it('says honestly that no profile is included and offers nothing to select', async () => {
    await open(
      harness({
        ...LIST,
        profiles: [],
        suggestion: null,
        selections: [{ pipelineId: 'default', profileId: null, source: 'none', status: null, staleProfileId: null }],
      }),
    );
    expect(screen.getByText('No satellite profiles are included in this version')).toBeInTheDocument();
    expect(screen.getByText('No satellite is selected and none can be suggested.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Select as active satellite' })).toBeNull();
    expect(screen.queryByRole('tab')).toBeNull();
  });

  it('lists the files that were not accepted and the overrides that match nothing', async () => {
    await open(
      harness({
        ...LIST,
        skipped: [{ origin: 'broken.json', reasons: ['`status.source` is required'] }],
        ignoredOverrides: [{ key: 'ghost/main', reason: 'unknown_profile' }],
      }),
    );
    expect(screen.getByText('Some profile files were not accepted')).toBeInTheDocument();
    expect(screen.getByText('broken.json')).toBeInTheDocument();
    expect(screen.getByText(/status\.source` is required/u)).toBeInTheDocument();
    expect(screen.getByText('Some overrides match nothing')).toBeInTheDocument();
    expect(screen.getByText(/no such profile/u)).toBeInTheDocument();
  });

  it('shows an error block with a retry when the list cannot be read', async () => {
    const load = vi.fn<SatelliteApi['getSatellites']>(() =>
      Promise.reject(
        new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'x', status: null }),
      ),
    );
    renderCollectionScreen(<SatelliteManagerPage api={{ getSatellites: load, selectSatellite: vi.fn() }} />, 'satellite-manager');
    await settle();
    expect(document.querySelector('.alert.error')).not.toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(load).toHaveBeenCalledTimes(2);
  });

  it('is in Brazilian Portuguese', async () => {
    await open(harness(), 'pt-BR');
    expect(screen.getByRole('heading', { level: 1, name: 'Satellite Manager' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Selecionar como satélite ativo' })).toBeInTheDocument();
    expect(screen.getByText('Sugestão, só vale depois que você selecionar')).toBeInTheDocument();
    expect(screen.getAllByText(/Fonte: Synthetic test data/u).length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole('tab', { name: 'Transmissões' }));
    expect(screen.getAllByText('Circular à direita').length).toBeGreaterThan(0);
  });

  it('has the same satellite keys in both languages', () => {
    const keys = (language: 'en' | 'pt-BR') =>
      [...CATALOGS[language].keys()].filter((key) => key.startsWith('satellites.')).sort();
    expect(keys('pt-BR')).toEqual(keys('en'));
    expect(keys('en').length).toBeGreaterThan(40);
  });

  it('has no accessibility violation in either theme', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <RouterProvider router={createMemoryRouter([{ path: '*', element: <SatelliteManagerPage api={harness().api} /> }])} />
      </TestProviders>,
    );
  });
});

describe('the Satellite Manager permissions', () => {
  it('shows the profiles without the select button to a user who cannot manage satellites', async () => {
    const h = harness();
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['satellites.view'])}>
        <SatelliteManagerPage api={h.api} />
      </PermissionsProvider>,
      'satellite-manager',
    );
    await settle();
    expect(screen.getAllByRole('button').length).toBeGreaterThan(0);
    expect(screen.queryByRole('button', { name: 'Select as active satellite' })).toBeNull();
  });

  it('shows the select button to a user who can manage satellites', async () => {
    const h = harness();
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['satellites.view', 'satellites.manage'])}>
        <SatelliteManagerPage api={h.api} />
      </PermissionsProvider>,
      'satellite-manager',
    );
    await settle();
    expect(screen.getByRole('button', { name: 'Select as active satellite' })).toBeInTheDocument();
  });
});
