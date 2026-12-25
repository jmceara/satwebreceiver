// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { definitionOf, type EnhancedProductsApi } from '../../api/enhancedProducts';
import { ApiClientError } from '../../api/errors';
import { CATALOGS } from '../../i18n/catalog';
import { renderCollectionScreen, type StyleOptions } from '../../test/collection';
import { EnhancedProductRulesPage } from './EnhancedProductRulesPage';
import { buildRule, CUSTOM_STEPS, formOf, formWithChanges, optionOfProblem, ruleSettingsGroups } from './ruleModel';
import { FC, rule, services, stateOf, TABLES, tables } from './rulesFakes';

async function show(api: EnhancedProductsApi, options: StyleOptions = {}) {
  const view = renderCollectionScreen(<EnhancedProductRulesPage api={api} tables={tables} />, 'enhanced-product-rules', { mode: 'advanced', ...options });
  await waitFor(() => {
    expect(document.querySelector('[data-style], .empty-state')).not.toBeNull();
  });
  await act(async () => {
    for (let step = 0; step < 10; step += 1) await Promise.resolve();
  });
  return view;
}

function openGroups() {
  for (const toggle of document.querySelectorAll<HTMLButtonElement>('.detail-group-toggle[aria-expanded="false"]')) fireEvent.click(toggle);
}

const CHOICES = { tables: TABLES.builtin, compositions: stateOf().compositions, composites: stateOf().composites };
const t = (key: string) => key;

describe('the layout styles (task 340)', () => {
  it.each(['list-detail', 'table-panel', 'item-page', 'levels'] as const)('lists, switches and changes a rule in the %s style', async (style) => {
    const api = services();
    const list = await show(api, { style });
    expect(document.querySelector(`[data-style="${style}"]`)).not.toBeNull();
    for (const name of ['Channel ch13-enhanced', 'False colour (FC)', 'Channel broken']) expect(screen.getAllByText(name).length).toBeGreaterThan(0);
    // The states: a rule that runs is Available, one that cannot run a Warning with its reason.
    expect(screen.getAllByText('Available').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Warning').length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: /New rule/ }).length).toBeGreaterThan(0);
    list.unmount();

    const item = await show(api, { style, path: '/enhanced-product-rules/fc' });
    fireEvent.click(screen.getAllByRole('button', { name: 'Switch off' })[0] as HTMLElement);
    await waitFor(() => {
      expect(api.saveRule).toHaveBeenCalledWith('fc', expect.objectContaining({ enabled: false, recipe: { type: 'composition', example: 'false-colour-fc' } }));
    });
    item.unmount();

    // The Settings section saves this rule alone.
    api.saveRule.mockClear();
    await show(api, { style, path: '/enhanced-product-rules/fc/settings' });
    if (style === 'levels') fireEvent.click(screen.getByRole('button', { name: /^Rule/ }));
    fireEvent.change(screen.getByRole('textbox', { name: /^Name/ }), { target: { value: 'False colour' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(api.saveRule).toHaveBeenCalledWith('fc', { ...definitionOf(FC), name: 'False colour' });
    });
  });
});

describe('the credit of the tables (task 380)', () => {
  it('shows the credit of the tables a built-in composition uses in the overview of the rule, in both languages', async () => {
    for (const language of ['en', 'pt-BR'] as const) {
      const view = await show(services(), { language, path: '/enhanced-product-rules/fc' });
      expect(screen.getAllByText('Table: Harry Dove-Robinson, wx-star.com.').length).toBeGreaterThan(0);
      expect(CATALOGS[language].get('enhancedProductRules.credit')).toBeTruthy();
      view.unmount();
    }
  });

  it('shows no credit row for a chain', async () => {
    await show(services(), { path: '/enhanced-product-rules/ch13-enhanced' });
    expect(screen.queryByText(/Harry Dove-Robinson/)).toBeNull();
  });
});

describe('the Settings section', () => {
  it('draws the recipe fields of the type the rule makes and puts a problem of the server on its field', async () => {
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
    await show(api, { path: '/enhanced-product-rules/fc/settings' });
    openGroups();
    // A composition: its recipe (the only one offered, so a fact) and the wait, no colour table, channels or steps.
    expect(screen.getByText('False colour (FC) (2, 13)')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /^Minutes to wait/ })).toHaveValue('5');
    expect(screen.queryByRole('combobox', { name: /^Colour table/ })).toBeNull();
    expect(screen.queryByRole('textbox', { name: /^Channels/ })).toBeNull();
    fireEvent.change(screen.getByRole('textbox', { name: /^Name/ }), { target: { value: 'FC' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(await screen.findByText('unknown recipe')).toBeInTheDocument();

    // Changing to a chain with other steps draws the steps as JSON, checked before sending.
    fireEvent.change(screen.getByRole('combobox', { name: /^What it makes/ }), { target: { value: 'chain' } });
    fireEvent.change(screen.getByRole('combobox', { name: /^Colour table/ }), { target: { value: CUSTOM_STEPS } });
    fireEvent.change(screen.getByRole('textbox', { name: /^Steps/ }), { target: { value: 'not json' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(await screen.findByText('Write a JSON list of at least one step.')).toBeInTheDocument();
    expect(api.saveRule).toHaveBeenCalledTimes(1);
  });

  it('shows no editor field in the Simple mode and says the Advanced mode has them', async () => {
    await show(services(), { mode: 'simple', path: '/enhanced-product-rules/ch13-enhanced/settings' });
    expect(screen.queryByRole('textbox', { name: /^Name/ })).toBeNull();
    expect(screen.getByText(/more settings are shown in Advanced mode/)).toBeInTheDocument();
    // The Preview section is an Advanced one.
    expect(screen.queryByRole('link', { name: 'Preview' })).toBeNull();
  });

  it('speaks both languages', async () => {
    for (const language of ['en', 'pt-BR'] as const) {
      const view = await show(services(), { language, path: '/enhanced-product-rules/ch13-enhanced' });
      const text = (key: string) => CATALOGS[language].get(`enhancedProductRules.${key}`) ?? key;
      expect(screen.getAllByRole('button', { name: text('switchOff') }).length).toBeGreaterThan(0);
      expect(screen.getAllByText(text('made')).length).toBeGreaterThan(0);
      view.unmount();
    }
  });
});

describe('the rule model', () => {
  it('turns the changes of the Settings section into the rule the editor makes', () => {
    const form = formOf('ch13', definitionOf(rule('ch13')));
    const changed = formWithChanges(form, { recipeType: 'composite', regions: [], legend: true }, CHOICES);
    const built = buildRule(changed, t);
    expect(built.ok && built.rule).toEqual(
      expect.objectContaining({ recipe: { type: 'composite', example: 'fc-ir-cold-tops-blend' }, regions: [], legend: true, waitMinutes: 5 }),
    );
    const chain = formWithChanges(formOf('fc', definitionOf(FC)), { recipeType: 'chain', preset: 'gradient:goestools-ir', channels: '13' }, CHOICES);
    const again = buildRule(chain, t);
    expect(again.ok && again.rule.recipe).toEqual({ type: 'chain', steps: [{ id: 'gradient', parameters: { preset: 'goestools-ir' } }] });
  });

  it('makes an animation only when asked for (2 to 48 frames), by default none, and refuses the rest (task 392)', () => {
    const form = formOf('ch13', definitionOf(rule('ch13')));
    expect(form.animationFrames).toBe('0');
    const none = buildRule(form, t);
    expect(none.ok && none.rule).not.toHaveProperty('animationFrames');
    const on = buildRule(formWithChanges(form, { animationFrames: 12, animationFrameMs: 400 }, CHOICES), t);
    expect(on.ok && on.rule).toEqual(expect.objectContaining({ animationFrames: 12, animationFrameMs: 400 }));
    const shown = formOf('ch13', definitionOf(rule('ch13', { animationFrames: 8, animationFrameMs: 250 })));
    expect([shown.animationFrames, shown.animationFrameMs]).toEqual(['8', '250']);
    for (const changes of [{ animationFrames: 1 }, { animationFrames: 49 }, { animationFrames: 4, animationFrameMs: 50 }, { animationFrames: 4, animationFrameMs: 2001 }]) {
      const refused = buildRule(formWithChanges(form, changes, CHOICES), t);
      expect(refused.ok).toBe(false);
      expect(Object.keys(refused.ok ? {} : refused.errors)[0]).toBe('animationFrames' in changes && !('animationFrameMs' in changes) ? 'animationFrames' : 'animationFrameMs');
    }
    expect(optionOfProblem('images.enhancementRules.ch13.animationFrames', form)).toBe('animationFrames');
  });

  it('keeps the neighbouring scan a composition accepts, and offers it to a composition only (task 446)', () => {
    const form = formOf('fc', definitionOf(rule('fc', { ...FC, neighbourMinutes: 10 })));
    expect(form.neighbourMinutes).toBe('10');
    const kept = buildRule(formWithChanges(form, { legend: true }, CHOICES), t);
    expect(kept.ok && kept.rule.neighbourMinutes).toBe(10);
    const off = buildRule(formWithChanges(form, { neighbourMinutes: 0 }, CHOICES), t);
    expect(off.ok && off.rule).not.toHaveProperty('neighbourMinutes');
    const refused = buildRule(formWithChanges(form, { neighbourMinutes: 16 }, CHOICES), t);
    expect(Object.keys(refused.ok ? {} : refused.errors)).toEqual(['neighbourMinutes']);
    const chain = buildRule(formWithChanges(form, { recipeType: 'chain', preset: 'gradient:goestools-ir', channels: '13' }, CHOICES), t);
    expect(chain.ok && chain.rule).not.toHaveProperty('neighbourMinutes');
    expect(optionOfProblem('images.enhancementRules.fc.neighbourMinutes', form)).toBe('neighbourMinutes');
  });

  it('puts a problem on the field that holds it', () => {
    const composition = formOf('fc', definitionOf(FC));
    const chain = formOf('ch13', definitionOf(rule('ch13')));
    expect(optionOfProblem('recipe.example', composition)).toBe('composition');
    expect(optionOfProblem('example', composition)).toBe('composition');
    expect(optionOfProblem('recipe.steps', chain)).toBe('preset');
    expect(optionOfProblem('steps', { ...chain, preset: CUSTOM_STEPS })).toBe('steps');
    expect(optionOfProblem('images.enhancementRules.ch13.overlay.colour', chain)).toBe('colour');
    expect(optionOfProblem('waitMinutes', composition)).toBe('waitMinutes');
    expect(optionOfProblem('something.else', chain)).toBeNull();
  });

  it('keeps the identifier fixed and every editor field advanced through the registry key', () => {
    const groups = ruleSettingsGroups(t, formOf('ch13', definitionOf(rule('ch13'))), CHOICES);
    const fields = groups.flatMap((group) => group.fields);
    expect(fields.find((field) => field.option === 'id')?.control).toEqual({ type: 'choice', choices: [{ value: 'ch13', label: 'ch13' }] });
    expect(fields.every((field) => field.mode === undefined && field.key.startsWith('images.enhancementRules.ch13.'))).toBe(true);
  });
});
