// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';

import type { EnhancedProductsApi } from '../../api/enhancedProducts';
import { isEnhancedProductsState } from '../../api/enhancedProducts';
import { ApiClientError } from '../../api/errors';
import type { InterfaceMode } from '../../shared/interfaceMode';
import { PermissionsProvider } from '../../app/permissions';
import { accessibilityViolations } from '../../test/axe';
import { renderCollectionScreen, type StyleOptions } from '../../test/collection';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { EnhancedProductRulesPage } from '../enhanced-product-rules/EnhancedProductRulesPage';
import { utcOf } from '../enhanced-product-rules/ruleModel';
import { rule, services, stateOf, tables } from '../enhanced-product-rules/rulesFakes';
import { EnhancedProductsPanel } from './EnhancedProductsPanel';

function wrap(ui: ReactElement, mode: InterfaceMode = 'simple', language?: 'en' | 'pt-BR') {
  return (
    <TestProviders language={language} mode={mode}>
      <MemoryRouter>{ui}</MemoryRouter>
    </TestProviders>
  );
}

const settle = () =>
  act(async () => {
    for (let step = 0; step < 10; step += 1) await Promise.resolve();
  });

/** The rules screen (task 340), where the rules of the former panel are listed, switched and edited. */
async function show(api: EnhancedProductsApi, options: StyleOptions = {}) {
  const view = renderCollectionScreen(<EnhancedProductRulesPage api={api} tables={tables} />, 'enhanced-product-rules', options);
  await waitFor(() => {
    expect(document.querySelector('[data-style], .empty-state')).not.toBeNull();
  });
  await settle();
  return view;
}

describe('the enhanced products panel of Configuration → Images', () => {
  it('says what the master switch does, the counters, and links to the rules', async () => {
    render(wrap(<EnhancedProductsPanel api={services()} />));
    await settle();
    expect(screen.getByTestId('enhanced-products-state').textContent).toContain('2 rules make their products');
    const counters = screen.getByTestId('enhanced-products-counters');
    expect(within(counters).getByText('Products made').nextSibling?.textContent).toBe('22');
    // The rules are edited in their own screen since task 340 (ADR-038 decision 8).
    expect(screen.getByTestId('enhanced-products-moved').textContent).toContain('The 3 rules are not edited here any more');
    expect(screen.getByRole('link', { name: 'Open Enhanced Product Rules' })).toHaveAttribute('href', '/enhanced-product-rules');
    expect(screen.queryByRole('switch')).toBeNull();
  });

  it('says that nothing runs while the master switch is off', async () => {
    render(wrap(<EnhancedProductsPanel api={services(stateOf({ enabled: false }))} />));
    await settle();
    expect(screen.getByTestId('enhanced-products-state').textContent).toContain('no rule runs');
  });

  it('shows the progress of a running back-fill and cancels it in the Advanced mode', async () => {
    const running = services(
      stateOf({ backfill: { rule: 'fc', from: '', to: '', total: 10, processed: 4, made: 3, skipped: 1, failed: 0, running: true, cancelled: false } }),
    );
    render(wrap(<EnhancedProductsPanel api={running} />, 'advanced'));
    await settle();
    expect(screen.getByTestId('enhanced-products-backfill').textContent).toContain('Back-fill of fc: 4 of 10 images, 3 made');
    fireEvent.click(screen.getByRole('button', { name: 'Cancel the back-fill' }));
    await settle();
    expect(running.cancelBackfill).toHaveBeenCalled();
  });

  it('is accessible in both themes', async () => {
    await expectAccessibleInBothThemes(wrap(<EnhancedProductsPanel api={services()} />, 'advanced'));
  });
});

describe('the rules of the enhanced products (the former panel, on the screen of task 340)', () => {
  it('lists every rule with what it reads and its state, and only switches them in the Simple mode', async () => {
    await show(services(), { mode: 'simple', path: '/enhanced-product-rules/fc' });
    expect(screen.getAllByText('False colour (FC)').length).toBeGreaterThan(0);
    expect(screen.getAllByText(/needs channels 2, 13/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/Cannot run: recipe.steps: step 1: unknown operation/).length).toBeGreaterThan(0);
    // The Simple mode switches a rule on or off; the editor is the Advanced way.
    expect(screen.getByRole('button', { name: 'Switch off' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Duplicate' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'New rule' })).toBeNull();
    expect(screen.getByText(/Switch to the Advanced mode/)).toBeInTheDocument();
  });

  it('says that nothing runs while the master switch is off', async () => {
    await show(services(stateOf({ enabled: false })), { mode: 'simple' });
    expect(screen.getByTestId('enhanced-products-state').textContent).toContain('no rule runs');
  });

  it('turns a rule off by saving it with its flag', async () => {
    const api = services();
    await show(api, { mode: 'simple', path: '/enhanced-product-rules/ch13-enhanced' });
    fireEvent.click(screen.getByRole('button', { name: 'Switch off' }));
    await settle();
    expect(api.saveRule).toHaveBeenCalledWith('ch13-enhanced', expect.objectContaining({ enabled: false, name: 'Channel ch13-enhanced' }));
  });

  it('edits a rule in the Advanced mode and sends what the Settings section says', async () => {
    const api = services();
    await show(api, { mode: 'advanced', path: '/enhanced-product-rules/ch13-enhanced/settings' });
    for (const toggle of document.querySelectorAll<HTMLButtonElement>('.detail-group-toggle[aria-expanded="false"]')) fireEvent.click(toggle);
    fireEvent.change(screen.getByRole('textbox', { name: /^Channels/ }), { target: { value: '13, 14' } });
    fireEvent.click(screen.getByRole('checkbox', { name: 'M1' }));
    fireEvent.click(screen.getByRole('switch', { name: 'Latitude and longitude grid' }));
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    await settle();
    expect(api.saveRule).toHaveBeenCalledWith(
      'ch13-enhanced',
      expect.objectContaining({
        enabled: true,
        channels: ['13', '14'],
        regions: ['FD', 'M1'],
        overlay: { borders: true, states: true, grid: true, colour: 'white' },
        recipe: { type: 'chain', steps: [{ id: 'gradient', parameters: { preset: 'goestools-ir' } }] },
      }),
    );
  });

  it('refuses an invalid new rule before sending it and shows the server reason after', async () => {
    const api = services();
    api.saveRule.mockImplementationOnce(() =>
      Promise.reject(
        new ApiClientError({
          kind: 'api',
          code: 'image.invalid_rule',
          message: 'The rule cannot run.',
          status: 400,
          fields: [{ field: 'recipe.example', code: 'image.invalid_rule', message: 'unknown recipe' }],
        }),
      ),
    );
    await show(api, { mode: 'advanced' });
    fireEvent.click(screen.getAllByRole('button', { name: 'New rule' })[0] as HTMLElement);
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'New rule' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save the rule' }));
    await settle();
    expect(api.saveRule).not.toHaveBeenCalled();
    expect(within(dialog).getByText(/Use lowercase letters/)).toBeInTheDocument();
    fireEvent.change(within(dialog).getByRole('textbox', { name: /Identifier/ }), { target: { value: 'mine' } });
    fireEvent.change(within(dialog).getByRole('textbox', { name: /Name/ }), { target: { value: 'Mine' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save the rule' }));
    await settle();
    expect(api.saveRule).toHaveBeenCalledTimes(1);
    expect(within(dialog).getByText(/recipe.example: unknown recipe/)).toBeInTheDocument();
  });

  it('previews a rule and says when no recent image is selected', async () => {
    const api = services();
    const { router } = await show(api, { mode: 'advanced', path: '/enhanced-product-rules/fc' });
    fireEvent.click(screen.getByRole('button', { name: 'Preview on a recent image' }));
    await settle();
    expect(router.state.location.pathname).toBe('/enhanced-product-rules/fc/preview');
    expect(api.preview).toHaveBeenCalledWith(
      expect.objectContaining({ recipe: { type: 'composition', example: 'false-colour-fc' } }),
      512,
      expect.anything(),
    );
    expect(await screen.findByText('No product of the last seven days is selected by this rule.')).toBeInTheDocument();
  });

  it('counts a back-fill before starting it, and shows the progress of a running one', async () => {
    const api = services();
    const view = await show(api, { mode: 'advanced', path: '/enhanced-product-rules/ch13-enhanced' });
    fireEvent.click(screen.getByRole('button', { name: 'Back-fill' }));
    await settle();
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByRole('button', { name: 'Start the back-fill' })).toBeDisabled();
    fireEvent.change(within(dialog).getByLabelText('From (UTC)'), { target: { value: '2026-11-18T00:00' } });
    fireEvent.change(within(dialog).getByLabelText('To (UTC)'), { target: { value: '2026-11-19T00:00' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Count the images' }));
    await settle();
    expect(api.countBackfill).toHaveBeenCalledWith('ch13-enhanced', '2026-11-18T00:00:00Z', '2026-11-19T00:00:00Z');
    expect(within(dialog).getByTestId('enhanced-products-count').textContent).toBe('12 images would be worked on.');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Start the back-fill' }));
    await settle();
    expect(api.startBackfill).toHaveBeenCalledWith('ch13-enhanced', '2026-11-18T00:00:00Z', '2026-11-19T00:00:00Z');
    view.unmount();

    const running = services(
      stateOf({ backfill: { rule: 'fc', from: '', to: '', total: 10, processed: 4, made: 3, skipped: 1, failed: 0, running: true, cancelled: false } }),
    );
    await show(running, { mode: 'advanced', path: '/enhanced-product-rules/fc' });
    expect(screen.getByTestId('enhanced-products-backfill').textContent).toContain('Back-fill of fc: 4 of 10 images, 3 made');
    // The rule being back-filled is Running; no other back-fill starts meanwhile.
    expect(screen.getAllByText('Running').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: 'Back-fill' })).toBeDisabled();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel the back-fill' }));
    await settle();
    expect(running.cancelBackfill).toHaveBeenCalled();
  });

  it('resets the rules to the defaults after a confirmation', async () => {
    const api = services();
    await show(api, { mode: 'advanced' });
    fireEvent.click(screen.getByRole('button', { name: 'Reset to the defaults' }));
    await settle();
    expect(api.reset).not.toHaveBeenCalled();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Reset to the defaults' }));
    await settle();
    expect(api.reset).toHaveBeenCalled();
  });

  describe('the Add missing built-in rules action (task 398)', () => {
    const MISSING = [
      { id: 'fc-usradioguy', name: 'False colour (USRadioguy)', enabled: false },
      { id: 'ch02-usradioguy', name: 'Channel 02 USRadioguy', enabled: true },
    ];

    it('shows the count, lists the names in the confirmation and reports what was added', async () => {
      const api = services(stateOf({ missingBuiltIn: MISSING }));
      await show(api, { mode: 'advanced' });
      fireEvent.click(screen.getByRole('button', { name: 'Add 2 missing built-in rules' }));
      await settle();
      expect(api.addMissing).not.toHaveBeenCalled();
      const dialog = screen.getByRole('dialog');
      expect(within(dialog).getByTestId('add-missing-names').textContent).toBe('False colour (USRadioguy)Channel 02 USRadioguy');
      expect(dialog.textContent).toContain('A built-in rule you deleted is restored');
      fireEvent.click(within(dialog).getByRole('button', { name: 'Add the rules' }));
      await settle();
      expect(api.addMissing).toHaveBeenCalledTimes(1);
      expect(await screen.findByText('Added: False colour (USRadioguy), Channel 02 USRadioguy.')).toBeInTheDocument();
    });

    describe('the animation of the built-in rules (task 400)', () => {
      const OLD = [
        { id: 'ch07-enhanced', name: 'Channel 07 enhanced', enabled: true },
        { id: 'ch08-enhanced', name: 'Channel 08 enhanced', enabled: true },
      ];

      it('offers the animation of the unedited built-in rules in the same confirmation, on by default, and reports it', async () => {
        const api = services(stateOf({ missingBuiltIn: MISSING.slice(0, 1), animationUpgradable: OLD }));
        await show(api, { mode: 'advanced' });
        fireEvent.click(screen.getByRole('button', { name: 'Add 1 missing built-in rule' }));
        await settle();
        const dialog = screen.getByRole('dialog');
        expect(dialog.textContent).toContain('The rules added make an animation');
        expect(within(dialog).getByRole('checkbox', { name: 'Also turn on the animation of 2 unedited built-in rules' })).toBeChecked();
        expect(within(dialog).getByTestId('animation-upgradable-names').textContent).toBe('Channel 07 enhancedChannel 08 enhanced');
        fireEvent.click(within(dialog).getByRole('button', { name: 'Add the rules' }));
        await settle();
        expect(api.addMissing).toHaveBeenCalledWith(true);
        expect(await screen.findByText(/Added: False colour \(USRadioguy\)\. The animation is on for 2 built-in rules\./)).toBeInTheDocument();
      });

      it('leaves the existing rules alone when the box is cleared', async () => {
        const api = services(stateOf({ missingBuiltIn: MISSING.slice(0, 1), animationUpgradable: OLD }));
        await show(api, { mode: 'advanced' });
        fireEvent.click(screen.getByRole('button', { name: 'Add 1 missing built-in rule' }));
        await settle();
        const dialog = screen.getByRole('dialog');
        fireEvent.click(within(dialog).getByRole('checkbox'));
        fireEvent.click(within(dialog).getByRole('button', { name: 'Add the rules' }));
        await settle();
        expect(api.addMissing).toHaveBeenCalledWith(false);
      });

      it('is its own action when nothing is missing, with a singular text for one rule', async () => {
        const api = services(stateOf({ animationUpgradable: OLD.slice(0, 1) }));
        await show(api, { mode: 'advanced' });
        const button = screen.getByRole('button', { name: 'Turn on the animation of 1 built-in rule' });
        expect(button).toBeEnabled();
        fireEvent.click(button);
        await settle();
        fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Turn on the animation' }));
        await settle();
        expect(api.addMissing).toHaveBeenCalledWith(true);
        expect(await screen.findByText('The animation is on for 1 built-in rule.')).toBeInTheDocument();
      });
    });

    it('says one rule, not 1 rules, in the line under the title', async () => {
      await show(services(stateOf({ rules: [rule('fc')] })), { mode: 'advanced' });
      expect(screen.getByText('1 rule makes its products as images arrive.')).toBeInTheDocument();
    });

    it('is disabled with a note when none is missing, and says so in Portuguese', async () => {
      await show(services(), { mode: 'advanced' });
      expect(screen.getByRole('button', { name: 'Add 0 missing built-in rules' })).toBeDisabled();
      expect(screen.getByText('No built-in rule is missing: this station has them all.')).toBeInTheDocument();
    });

    it('speaks Brazilian Portuguese and shows the failure of the server', async () => {
      const api = services(stateOf({ missingBuiltIn: MISSING.slice(0, 1) }));
      api.addMissing.mockRejectedValueOnce(new ApiClientError({ kind: 'api', code: 'image.invalid_rule', message: 'There are already 32 rules.', status: 400 }));
      await show(api, { mode: 'advanced', language: 'pt-BR' });
      fireEvent.click(screen.getByRole('button', { name: 'Adicionar 1 regra padrão ausente' }));
      await settle();
      fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Adicionar as regras' }));
      await settle();
      expect(await screen.findByText('There are already 32 rules.')).toBeInTheDocument();
    });

    it('is not offered in the Simple mode', async () => {
      await show(services(stateOf({ missingBuiltIn: MISSING })), { mode: 'simple' });
      expect(screen.queryByRole('button', { name: /missing built-in/ })).toBeNull();
    });
  });

  it('removes a rule after a confirmation and opens the list', async () => {
    const api = services();
    const { router } = await show(api, { mode: 'advanced', path: '/enhanced-product-rules/fc' });
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
    await settle();
    expect(api.removeRule).not.toHaveBeenCalled();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    await settle();
    expect(api.removeRule).toHaveBeenCalledWith('fc');
    expect(router.state.location.pathname).toBe('/enhanced-product-rules');
  });

  it('speaks Brazilian Portuguese', async () => {
    await show(services(), { mode: 'advanced', language: 'pt-BR', path: '/enhanced-product-rules/broken' });
    expect(screen.getAllByText(/Não pode ser executada/).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: 'Reprocessar' }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: 'Nova regra' }).length).toBeGreaterThan(0);
  });

  it('has no accessibility violation in either theme', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const view = await show(services(), { mode: 'advanced', path: '/enhanced-product-rules/ch13-enhanced' });
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      view.unmount();
    }
    delete document.documentElement.dataset.theme;
  });

  it('reads a datetime-local value as UTC and accepts the state the server sends', () => {
    expect(utcOf('2026-11-19T12:30')).toBe('2026-11-19T12:30:00Z');
    expect(utcOf('2026-11-19')).toBeNull();
    expect(isEnhancedProductsState(stateOf())).toBe(true);
    expect(isEnhancedProductsState({ ...stateOf(), rules: [{ id: 'x' }] })).toBe(false);
  });
});

describe('enhanced products permissions', () => {
  it('shows the rules without the switches and editing buttons to a user without images.process', async () => {
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['images.view'])}>
        <EnhancedProductRulesPage api={services()} tables={tables} />
      </PermissionsProvider>,
      'enhanced-product-rules',
      { mode: 'advanced', path: '/enhanced-product-rules/ch13-enhanced/settings' },
    );
    expect(await screen.findByText('Changing a rule needs the permission to process images.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Switch off' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Duplicate' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Reset to the defaults' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'New rule' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
  });

  it('shows them to a user with images.process', async () => {
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['images.view', 'images.process'])}>
        <EnhancedProductRulesPage api={services()} tables={tables} />
      </PermissionsProvider>,
      'enhanced-product-rules',
      { mode: 'advanced', path: '/enhanced-product-rules/ch13-enhanced' },
    );
    expect(await screen.findByRole('button', { name: 'Duplicate' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Switch off' })).toBeInTheDocument();
  });
});
