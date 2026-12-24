// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen, waitFor, within } from '@testing-library/react';
import { useEffect } from 'react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { UiPreferencesClient } from '../../api/uiPreferences';
import { TestProviders } from '../../test/providers';
import { PreferencesProvider, readCopy, useOptionalPreferencesService } from '../../shared/preferences';
import { InterfacePreferencesPicker } from './InterfacePreferencesPicker';

const DEFAULTS = { dashboardStyle: 'clean-analytics', dashboardPreset: 'owner', theme: 'dark', density: 'style', menuVariant: 'analytics' };

function renderPicker(client: UiPreferencesClient) {
  return render(
    <TestProviders language="en">
      <PreferencesProvider client={client}>
        <InterfacePreferencesPicker />
      </PreferencesProvider>
    </TestProviders>,
  );
}

/** Stands for the session bridge: tells the service who is signed in. */
function SignedIn({ name }: { readonly name: string }) {
  const service = useOptionalPreferencesService();
  useEffect(() => {
    void service?.attach(name);
  }, [service, name]);
  return null;
}

beforeEach(() => {
  window.localStorage.clear();
  vi.useFakeTimers({ shouldAdvanceTime: true });
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('the interface choices of Configuration → General', () => {
  it('offers the station default of each choice and applies a choice at once in this browser', async () => {
    const client: UiPreferencesClient = {
      getUiPreferences: () => Promise.resolve({ revision: null, updatedAt: null, preferences: null, defaults: DEFAULTS }),
      saveUiPreferences: () => Promise.reject(new Error('signed out: nothing is sent')),
    };
    renderPicker(client);
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    expect(await screen.findByRole('option', { name: 'Use the station default (Clean analytics)' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Use the station default (Analytics)' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Use the station default (Dark)' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Use the station default (The density of the style)' })).toBeInTheDocument();
    // The station default theme (dark) applies until the person chooses.
    await waitFor(() => {
      expect(document.documentElement.dataset['theme']).toBe('dark');
    });
    await user.selectOptions(screen.getByLabelText('Theme'), 'light');
    expect(document.documentElement.dataset['theme']).toBe('light');
    expect(readCopy()?.document?.theme).toBe('light');
    expect(screen.getByText(/Kept in this browser only/)).toBeInTheDocument();
    // Back to the station default.
    await user.selectOptions(screen.getByLabelText('Theme'), '');
    expect(document.documentElement.dataset['theme']).toBe('dark');
    expect(screen.getByLabelText('Theme')).toHaveValue('');
  });

  it('says so and offers both sides when two devices disagree', async () => {
    const saves: { menuVariant?: unknown }[] = [];
    const client: UiPreferencesClient = {
      getUiPreferences: () => Promise.resolve({ revision: 1, updatedAt: null, preferences: { schemaVersion: 1 }, defaults: DEFAULTS }),
      saveUiPreferences: (document) => {
        saves.push(document);
        if (saves.length > 2) return Promise.resolve({ revision: 5, updatedAt: 'now' });
        return Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'preferences.stale_revision',
            message: 'stale',
            status: 409,
            body: { revision: 4, preferences: { schemaVersion: 1, menuVariant: 'signal' } },
          }),
        );
      },
    };
    render(
      <TestProviders language="en">
        <PreferencesProvider client={client}>
          <SignedIn name="ana" />
          <InterfacePreferencesPicker />
        </PreferencesProvider>
      </TestProviders>,
    );
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    // The sign-in was read: the document of the server is the base.
    await screen.findByText(/Saved on the station/);
    // A style that this version does not draw is named, but cannot be chosen.
    const style = await screen.findByLabelText('Dashboard style');
    expect(within(style).getAllByRole('option', { name: /\(coming soon\)$/ }).every((option) => (option as HTMLOptionElement).disabled)).toBe(true);
    await user.selectOptions(screen.getByLabelText('Density'), 'compact');
    expect(screen.getByText(/Saving on the station in a moment/)).toBeInTheDocument();
    // The change goes out 2 s later, is refused twice, and the person is asked.
    await vi.advanceTimersByTimeAsync(2100);
    expect(await screen.findByText('Changed on another device', { selector: '.alert-title, strong, p, div' })).toBeInTheDocument();
    expect(saves).toHaveLength(2);
    await user.click(screen.getByRole('button', { name: 'Keep mine' }));
    await vi.advanceTimersByTimeAsync(10);
    expect(await screen.findByText(/Saved on the station/)).toBeInTheDocument();
    expect(saves[2]).toMatchObject({ density: 'compact', menuVariant: 'signal' });
  });
});
