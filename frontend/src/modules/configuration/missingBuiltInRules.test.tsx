// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';

import { PermissionsProvider } from '../../app/permissions';
import type { InterfaceMode } from '../../shared/interfaceMode';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { TestProviders } from '../../test/providers';
import { services, stateOf } from '../enhanced-product-rules/rulesFakes';
import { MissingBuiltInRules } from './MissingBuiltInRules';

const MISSING = [
  { id: 'fc-usradioguy', name: 'False colour (USRadioguy)', enabled: false },
  { id: 'ch02-usradioguy', name: 'Channel 02 USRadioguy', enabled: true },
];

const settle = () =>
  act(async () => {
    for (let step = 0; step < 10; step += 1) await Promise.resolve();
  });

function view(api: ReturnType<typeof services>, mode: InterfaceMode, granted: readonly string[] = ['images.view', 'images.process']) {
  return (
    <TestProviders mode={mode}>
      <PermissionsProvider granted={new Set(granted)}>
        <MemoryRouter>
          <MissingBuiltInRules api={api} />
        </MemoryRouter>
      </PermissionsProvider>
    </TestProviders>
  );
}

describe('the missing built-in rules notice of Configuration → Images (owner correction 2026-12-24)', () => {
  for (const mode of ['simple', 'advanced'] as const) {
    it(`counts the missing rules from the station's list and adds them after a confirmation, in the ${mode} mode`, async () => {
      const api = services(stateOf({ missingBuiltIn: MISSING }));
      render(view(api, mode));
      await settle();
      expect(screen.getByTestId('missing-built-in-notice').textContent).toContain('2 built-in automatic rules are missing');
      fireEvent.click(screen.getByRole('button', { name: 'Add 2 missing built-in rules' }));
      await settle();
      expect(api.addMissing).not.toHaveBeenCalled();
      const dialog = screen.getByRole('dialog');
      expect(within(dialog).getByTestId('add-missing-names').textContent).toBe('False colour (USRadioguy)Channel 02 USRadioguy');
      fireEvent.click(within(dialog).getByRole('button', { name: 'Add the rules' }));
      await settle();
      expect(api.addMissing).toHaveBeenCalledWith(false);
      // The list is read again after the addition.
      expect(api.getState).toHaveBeenCalledTimes(2);
    });
  }

  it('shows nothing when no built-in rule is missing', async () => {
    render(view(services(stateOf({ missingBuiltIn: [] })), 'simple'));
    await settle();
    expect(screen.queryByTestId('missing-built-in-notice')).toBeNull();
    expect(screen.queryByRole('button', { name: /missing built-in rule/ })).toBeNull();
  });

  it('says so, with no action, for a user who may not process images', async () => {
    render(view(services(stateOf({ missingBuiltIn: MISSING.slice(0, 1) })), 'simple', ['images.view']));
    await settle();
    expect(screen.getByTestId('missing-built-in-notice').textContent).toContain('1 built-in automatic rule is missing');
    expect(screen.queryByRole('button', { name: /missing built-in rule/ })).toBeNull();
  });

  it('is accessible in both themes', async () => {
    await expectAccessibleInBothThemes(view(services(stateOf({ missingBuiltIn: MISSING })), 'simple'));
  });
});
