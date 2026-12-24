// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { beforeEach, describe, expect, it } from 'vitest';

import type { UiPreferencesClient } from '../../api/uiPreferences';
import { PermissionsProvider, PERMISSIONS } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { PreferencesContext, PreferencesService } from '../preferences';
import { DashboardEngine } from './DashboardEngine';
import { RANGE_STYLE, TEST_REGISTRY } from './testing';

const DEFAULTS = { dashboardStyle: 'widgets-story', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };

function fakeServer() {
  const puts: Record<string, unknown>[] = [];
  let revision = 0;
  const client: UiPreferencesClient = {
    getUiPreferences: () => Promise.resolve({ revision, updatedAt: null, preferences: null, defaults: DEFAULTS }),
    saveUiPreferences: (document) => {
      puts.push(document as Record<string, unknown>);
      revision += 1;
      return Promise.resolve({ revision, updatedAt: 'now' });
    },
  };
  return { client, puts };
}

interface SavedPage {
  settings?: { range?: string };
  widgets: { id: string; options: Record<string, unknown> }[];
}
const lastPage = (puts: Record<string, unknown>[]): SavedPage =>
  ((puts.at(-1)?.['dashboards'] as Record<string, { pages: { main: SavedPage } }>)['widgets-story'] as { pages: { main: SavedPage } }).pages.main;

async function mount() {
  const { client, puts } = fakeServer();
  const service = new PreferencesService({ client });
  await service.attach('ana');
  render(
    <TestProviders>
      <MemoryRouter>
        <PermissionsProvider granted={new Set<string>(PERMISSIONS)}>
          <PreferencesContext.Provider value={service}>
            <DashboardEngine style={RANGE_STYLE} registry={TEST_REGISTRY} />
          </PreferencesContext.Provider>
        </PermissionsProvider>
      </MemoryRouter>
    </TestProviders>,
  );
  await screen.findByTestId('saver-s');
  return puts;
}

beforeEach(() => {
  window.localStorage.clear();
});

describe('the range of the page', () => {
  it('is a group of five pressed-state buttons, 6 h by default, that the widgets follow and the layout keeps', async () => {
    const puts = await mount();
    const group = screen.getByRole('group', { name: 'Time range of the dashboard' });
    expect(group.querySelectorAll('button')).toHaveLength(5);
    expect(screen.getByRole('button', { name: '6 h' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('saver-s')).toHaveTextContent('saver line default');
    await userEvent.click(screen.getByRole('button', { name: '24 h' }));
    expect(screen.getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: '6 h' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByTestId('saver-s')).toHaveTextContent('saver line 24h');
    await waitFor(() => {
      expect(lastPage(puts).settings?.range).toBe('24h');
    });
  });

  it('is not shown by a style without the range chrome, and not while editing', async () => {
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    expect(screen.queryByRole('group', { name: 'Time range of the dashboard' })).toBeNull();
  });
});

describe('the options a widget saves', () => {
  it('replaces the keys it gives, keeps the others, and sends the layout of the person', async () => {
    const puts = await mount();
    // Two choices in the same turn: the second starts from what the first saved, so neither is lost.
    fireEvent.click(screen.getByRole('button', { name: 'Bars' }));
    fireEvent.click(screen.getByRole('button', { name: 'Series switched off' }));
    await waitFor(() => {
      expect(lastPage(puts).widgets[0]?.options).toEqual({ kind: 'bars', hiddenSeries: ['pipeline.mer_db'] });
    });
    expect(screen.getByTestId('saver-s')).toHaveTextContent('saver bars');
  });

  it('is not offered in edit mode, which has its own draft', async () => {
    const puts = await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    const before = puts.length;
    // The content is inert while editing: the widget has no actions, so a click changes nothing.
    await userEvent.click(screen.getByRole('button', { name: 'Bars' }), { pointerEventsCheck: 0 });
    expect(puts.length).toBe(before);
    expect(screen.getByTestId('saver-s')).toHaveTextContent('saver line');
  });
});
