// SPDX-License-Identifier: GPL-3.0-or-later

import { render, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { UiPreferencesClient } from '../../api/uiPreferences';
import { SessionContext, type Session } from '../../app/session';
import { PreferencesProvider, PreferencesSessionBridge } from '.';

const DEFAULTS = { dashboardStyle: 'widgets-story', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };

function session(name: string | null): Session {
  return {
    authenticationActive: true,
    user: name === null ? null : { name, role: 'operator' },
    ended: false,
    setup: null,
    setupAdministrator: vi.fn(),
    changePassword: vi.fn(),
    signIn: vi.fn(),
    signOut: vi.fn(),
    signOutEverywhere: vi.fn(),
  };
}

beforeEach(() => {
  window.localStorage.clear();
});

describe('the session bridge', () => {
  it('reads the server once for nobody, then again for each person who signs in', async () => {
    const getUiPreferences = vi.fn(() =>
      Promise.resolve({ revision: 0, updatedAt: null, preferences: null, defaults: DEFAULTS }),
    );
    const client: UiPreferencesClient = { getUiPreferences, saveUiPreferences: vi.fn() };
    const tree = (name: string | null) => (
      <PreferencesProvider client={client}>
        <SessionContext.Provider value={session(name)}>
          <PreferencesSessionBridge />
        </SessionContext.Provider>
      </PreferencesProvider>
    );
    const view = render(tree('ana'));
    await waitFor(() => {
      expect(getUiPreferences).toHaveBeenCalledTimes(1);
    });
    view.rerender(tree('bruno'));
    await waitFor(() => {
      expect(getUiPreferences).toHaveBeenCalledTimes(2);
    });
    // The same person again changes nothing.
    view.rerender(tree('bruno'));
    expect(getUiPreferences).toHaveBeenCalledTimes(2);
  });
});
