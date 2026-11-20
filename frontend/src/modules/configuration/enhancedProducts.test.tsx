// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import type { EnhancedProductsApi, EnhancedProductsState, RuleDefinition, RuleView } from '../../api/enhancedProducts';
import { isEnhancedProductsState } from '../../api/enhancedProducts';
import { ApiClientError } from '../../api/errors';
import type { BuiltinTable } from '../../api/imageTables';
import type { InterfaceMode } from '../../shared/interfaceMode';
import { PermissionsProvider } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { EnhancedProductsPanel, utcOf } from './EnhancedProductsPanel';

function rule(id: string, change: Partial<RuleView> = {}): RuleView {
  return {
    id,
    name: `Channel ${id}`,
    enabled: true,
    kind: 'enhanced',
    satellites: ['goes-19'],
    regions: ['FD'],
    channels: ['13'],
    products: [],
    recipe: { type: 'chain', steps: [{ id: 'gradient', parameters: { preset: 'goestools-ir' } }] },
    overlay: { borders: true, states: true, grid: false, colour: 'white' },
    legend: false,
    waitMinutes: 5,
    problem: null,
    needs: [],
    status: { done: 4, skipped: 1, failed: 0, givenUp: 0, replaced: 0, lastError: null, lastMade: '2026-11-19T12:00:00Z' },
    ...change,
  };
}

const FC = rule('fc', {
  name: 'False colour (FC)',
  kind: 'false-colour',
  channels: [],
  recipe: { type: 'composition', example: 'false-colour-fc' },
  needs: ['2', '13'],
});
const BROKEN = rule('broken', { problem: { field: 'recipe.steps', reason: 'step 1: unknown operation' } });

function stateOf(change: Partial<EnhancedProductsState> = {}): EnhancedProductsState {
  return {
    enabled: true,
    running: true,
    counters: { waiting: 1, done: 22, skipped: 5, givenUp: 1, failed: 0, dropped: 0 },
    backfill: null,
    rules: [rule('ch13-enhanced'), FC, BROKEN],
    compositions: [{ id: 'false-colour-fc', title: 'False colour (FC)', note: 'Example', requires: ['2', '13'] }],
    composites: [{ id: 'fc-ir-cold-tops-blend', title: 'Cold tops over FC', note: 'Visual', requires: ['2', '13'] }],
    maxRules: 32,
    maxBackfillDays: 31,
    ...change,
  };
}

const TABLES: { builtin: readonly BuiltinTable[] } = {
  builtin: [
    {
      id: 'goestools-ir',
      kind: 'gradient',
      title: 'Goestools infrared',
      description: '',
      unit: 'K',
      range: null,
      transparent: false,
      credit: { source: '', author: '', license: '', url: '', note: '' },
    },
  ],
};

function services(state: EnhancedProductsState = stateOf()) {
  const api = {
    getState: vi.fn(() => Promise.resolve(state)),
    setEnabled: vi.fn(() => Promise.resolve(state)),
    saveRule: vi.fn((id: string, definition: RuleDefinition) => Promise.resolve({ ...rule(id), ...definition })),
    removeRule: vi.fn(() => Promise.resolve(null)),
    reset: vi.fn(() => Promise.resolve(state)),
    preview: vi.fn(() =>
      Promise.resolve({
        ok: false as const,
        retryAfterSeconds: null,
        error: new ApiClientError({ kind: 'api', code: 'image.product_not_found', message: 'No product of the last seven days is selected by this rule.', status: 404 }),
      }),
    ),
    countBackfill: vi.fn(() => Promise.resolve({ count: 12, truncated: false })),
    startBackfill: vi.fn(() =>
      Promise.resolve({ rule: 'ch13-enhanced', from: '', to: '', total: 12, processed: 0, made: 0, skipped: 0, failed: 0, running: true, cancelled: false }),
    ),
    cancelBackfill: vi.fn(() => Promise.resolve(null)),
  } satisfies EnhancedProductsApi;
  return api;
}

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

describe('the enhanced products panel', () => {
  it('says what the master switch does, the counters and every rule with its state', async () => {
    render(wrap(<EnhancedProductsPanel api={services()} tables={() => Promise.resolve(TABLES)} />));
    await settle();
    expect(screen.getByTestId('enhanced-products-state').textContent).toContain('2 rules make their products');
    const counters = screen.getByTestId('enhanced-products-counters');
    expect(within(counters).getByText('Products made').nextSibling?.textContent).toBe('22');
    const rules = screen.getByTestId('enhanced-products-rules');
    expect(within(rules).getByText('False colour (FC)', { selector: 'th' })).toBeInTheDocument();
    expect(within(rules).getByText(/needs channels 2, 13/)).toBeInTheDocument();
    expect(within(rules).getByText('Cannot run')).toBeInTheDocument();
    expect(within(rules).getByText(/recipe.steps: step 1: unknown operation/)).toBeInTheDocument();
    // The Simple mode switches a rule on or off; the editor is the Advanced way.
    expect(screen.queryByRole('button', { name: 'Edit' })).toBeNull();
    expect(screen.getByText(/Switch to the Advanced mode/)).toBeInTheDocument();
  });

  it('says that nothing runs while the master switch is off', async () => {
    render(wrap(<EnhancedProductsPanel api={services(stateOf({ enabled: false }))} tables={() => Promise.resolve(TABLES)} />));
    await settle();
    expect(screen.getByTestId('enhanced-products-state').textContent).toContain('no rule runs');
  });

  it('turns a rule off by saving it with its flag', async () => {
    const api = services();
    render(wrap(<EnhancedProductsPanel api={api} tables={() => Promise.resolve(TABLES)} />));
    await settle();
    fireEvent.click(screen.getByRole('switch', { name: 'Rule Channel ch13-enhanced on' }));
    await settle();
    expect(api.saveRule).toHaveBeenCalledWith('ch13-enhanced', expect.objectContaining({ enabled: false, name: 'Channel ch13-enhanced' }));
  });

  it('edits a rule in the Advanced mode and sends what the form says', async () => {
    const api = services();
    render(wrap(<EnhancedProductsPanel api={api} tables={() => Promise.resolve(TABLES)} />, 'advanced'));
    await settle();
    const row = screen.getByTestId('enhanced-products-rules').querySelector('tr[data-rule="ch13-enhanced"]') as HTMLElement;
    fireEvent.click(within(row).getByRole('button', { name: 'Edit' }));
    await settle();
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByRole('textbox', { name: /Identifier/ })).toBeDisabled();
    fireEvent.change(within(dialog).getByRole('textbox', { name: /Channels/ }), { target: { value: '13, 14' } });
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'M1' }));
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Latitude and longitude grid' }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save the rule' }));
    await settle();
    expect(api.saveRule).toHaveBeenCalledWith(
      'ch13-enhanced',
      expect.objectContaining({
        channels: ['13', '14'],
        regions: ['FD', 'M1'],
        overlay: { borders: true, states: true, grid: true, colour: 'white' },
        recipe: { type: 'chain', steps: [{ id: 'gradient', parameters: { preset: 'goestools-ir' } }] },
      }),
    );
  });

  it('refuses an invalid form before sending it and shows the server reason after', async () => {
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
    render(wrap(<EnhancedProductsPanel api={api} tables={() => Promise.resolve(TABLES)} />, 'advanced'));
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'Add a rule' }));
    await settle();
    const dialog = screen.getByRole('dialog');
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
    render(wrap(<EnhancedProductsPanel api={api} tables={() => Promise.resolve(TABLES)} />, 'advanced'));
    await settle();
    const row = screen.getByTestId('enhanced-products-rules').querySelector('tr[data-rule="fc"]') as HTMLElement;
    fireEvent.click(within(row).getByRole('button', { name: 'Edit' }));
    await settle();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Preview on a recent image' }));
    await settle();
    expect(api.preview).toHaveBeenCalledWith(
      expect.objectContaining({ recipe: { type: 'composition', example: 'false-colour-fc' } }),
      512,
      expect.anything(),
    );
    expect(screen.getByText('No product of the last seven days is selected by this rule.')).toBeInTheDocument();
  });

  it('counts a back-fill before starting it, and shows the progress of a running one', async () => {
    const api = services();
    render(wrap(<EnhancedProductsPanel api={api} tables={() => Promise.resolve(TABLES)} />, 'advanced'));
    await settle();
    const row = screen.getByTestId('enhanced-products-rules').querySelector('tr[data-rule="ch13-enhanced"]') as HTMLElement;
    fireEvent.click(within(row).getByRole('button', { name: 'Back-fill' }));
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

    const running = services(
      stateOf({ backfill: { rule: 'fc', from: '', to: '', total: 10, processed: 4, made: 3, skipped: 1, failed: 0, running: true, cancelled: false } }),
    );
    render(wrap(<EnhancedProductsPanel api={running} tables={() => Promise.resolve(TABLES)} />, 'advanced'));
    await settle();
    expect(screen.getByTestId('enhanced-products-backfill').textContent).toContain('Back-fill of fc: 4 of 10 images, 3 made');
    fireEvent.click(screen.getByRole('button', { name: 'Cancel the back-fill' }));
    await settle();
    expect(running.cancelBackfill).toHaveBeenCalled();
  });

  it('resets the rules to the defaults after a confirmation', async () => {
    const api = services();
    render(wrap(<EnhancedProductsPanel api={api} tables={() => Promise.resolve(TABLES)} />, 'advanced'));
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'Reset to the defaults' }));
    await settle();
    expect(api.reset).not.toHaveBeenCalled();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Reset to the defaults' }));
    await settle();
    expect(api.reset).toHaveBeenCalled();
  });

  it('speaks Brazilian Portuguese', async () => {
    render(wrap(<EnhancedProductsPanel api={services()} tables={() => Promise.resolve(TABLES)} />, 'advanced', 'pt-BR'));
    await settle();
    expect(screen.getByRole('heading', { name: 'Produtos realçados (imagens coloridas como no Goestools)' })).toBeInTheDocument();
    expect(screen.getByText('Não pode ser executada')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Reprocessar' }).length).toBeGreaterThan(0);
  });

  it('is accessible in both themes', async () => {
    await expectAccessibleInBothThemes(wrap(<EnhancedProductsPanel api={services()} tables={() => Promise.resolve(TABLES)} />, 'advanced'));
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
    render(
      wrap(
        <PermissionsProvider granted={new Set(['config.view'])}>
          <EnhancedProductsPanel api={services()} tables={() => Promise.resolve(TABLES)} />
        </PermissionsProvider>,
        'advanced',
      ),
    );
    await settle();
    const row = screen.getByTestId('enhanced-products-rules').querySelector('tr[data-rule="ch13-enhanced"]') as HTMLElement;
    expect(row).not.toBeNull();
    expect(within(row).queryByRole('button', { name: 'Edit' })).toBeNull();
    expect(within(row).queryByRole('checkbox')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Reset to defaults' })).toBeNull();
  });

  it('shows them to a user with images.process', async () => {
    render(
      wrap(
        <PermissionsProvider granted={new Set(['config.view', 'images.process'])}>
          <EnhancedProductsPanel api={services()} tables={() => Promise.resolve(TABLES)} />
        </PermissionsProvider>,
        'advanced',
      ),
    );
    await settle();
    const row = screen.getByTestId('enhanced-products-rules').querySelector('tr[data-rule="ch13-enhanced"]') as HTMLElement;
    expect(within(row).getByRole('button', { name: 'Edit' })).toBeInTheDocument();
  });
});
