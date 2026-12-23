// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { isAlertRules, type AlertRuleServices, type AlertRules } from '../../api/alerts';
import { ApiClientError } from '../../api/errors';
import { PermissionsProvider } from '../../app/permissions';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { RulesPanel } from './RulesPanel';
import { draftOf, newDraft, ruleBody, withSource } from './rulesModel';

function rules(extra: Partial<AlertRules> = {}): AlertRules {
  return {
    items: [
      { id: 'receiver-lost', source: 'device.disconnected', condition: 'active', forSeconds: 60, severity: 'critical', enabled: true, status: 'available' },
      { id: 'hot', source: 'system.temperature', condition: 'above', threshold: 80, forSeconds: 300, severity: 'warning', enabled: false, status: 'notImplemented' },
    ],
    noise: { repeatIntervalMinutes: 60, groupingSeconds: 30, quietPeriods: [], quietMinimumSeverity: 'critical' },
    revision: 7,
    ...extra,
  };
}

function refusal(field: string, code: string, message: string) {
  return new ApiClientError({ kind: 'api', code: 'validation.failed', message: 'Invalid', status: 400, errorClass: 'invalid_input', fields: [{ field, code, message }] });
}

function setup(held: AlertRules = rules(), save?: (section: string, values: Record<string, unknown>, revision: string) => Promise<unknown>) {
  const getAlertRules = vi.fn(() => Promise.resolve(held));
  const saveConfigSection = vi.fn(save ?? (() => Promise.resolve({ revision: '8', changedSections: ['alerts'], restartPending: [], warnings: [] })));
  const getConfig = vi.fn(() => Promise.resolve({ revision: '7', restartPending: [], settings: { alerts: { rules: {}, noise: {}, channels: { webhook: { enabled: true } } } } }));
  return { services: { api: { getAlertRules, getConfig, saveConfigSection } } as unknown as AlertRuleServices, getAlertRules, saveConfigSection };
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 30; i += 1) await Promise.resolve();
  });

async function show(services: AlertRuleServices, granted?: readonly string[], language?: 'pt-BR') {
  const panel = (
    <TestProviders language={language}>
      <RulesPanel services={services} />
    </TestProviders>
  );
  const view = render(granted === undefined ? panel : <PermissionsProvider granted={new Set(granted)}>{panel}</PermissionsProvider>);
  await settle();
  return view;
}

function change(label: string | RegExp, value: string) {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
}

describe('rule model', () => {
  it('checks the answer and builds the rule bodies', () => {
    expect(isAlertRules(rules())).toBe(true);
    expect(isAlertRules({ ...rules(), revision: 'x' })).toBe(false);
    expect(ruleBody(draftOf(rules().items[0] as never))).toEqual({ source: 'device.disconnected', condition: 'active', forSeconds: 60, severity: 'critical', enabled: true });
    expect(ruleBody({ ...newDraft(), source: 'system.temperature', condition: 'above', threshold: '75', forSeconds: '10' })).toMatchObject({ threshold: 75, forSeconds: 10 });
  });

  it('moves the condition and clears the threshold when the source changes', () => {
    const next = withSource({ ...newDraft(), source: 'system.cpu', condition: 'above', threshold: '90' }, 'device.disconnected');
    expect(next.condition).toBe('active');
    expect(next.threshold).toBe('');
  });
});

describe('RulesPanel', () => {
  it('lists the rules and marks a source this version does not read', async () => {
    const h = setup();
    await show(h.services);
    const rows = screen.getAllByRole('row');
    expect(rows).toHaveLength(3);
    expect(within(rows[2] as HTMLElement).getByText('Not Implemented')).toBeTruthy();
    expect(within(rows[2] as HTMLElement).getByText('80 celsius')).toBeTruthy();
  });

  it('creates a rule and saves the section with the revision read', async () => {
    const h = setup();
    await show(h.services);
    fireEvent.click(screen.getByRole('button', { name: 'Add rule' }));
    await settle();
    const source = screen.getByLabelText(/^Source/);
    // Every source is read since task 314: none is offered as Not Implemented.
    const options = within(source).getAllByRole('option');
    expect(options.length).toBe(23);
    expect(options.filter((option) => (option as HTMLOptionElement).disabled)).toEqual([]);
    change(/^Rule identifier/, 'no-products');
    change(/^Source/, 'products.received');
    change(/^Threshold/, '120');
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle();
    expect(h.saveConfigSection).toHaveBeenCalledTimes(1);
    const [section, values, revision] = h.saveConfigSection.mock.calls[0] as unknown as [string, { rules: Record<string, unknown>; noise: unknown }, string];
    expect(section).toBe('alerts');
    // What the rule editor does not show is saved as it was.
    expect(values).toHaveProperty('channels.webhook.enabled', true);
    expect(revision).toBe('7');
    expect(Object.keys(values.rules)).toEqual(['receiver-lost', 'hot', 'no-products']);
    expect(values.rules['no-products']).toEqual({ source: 'products.received', condition: 'absent', threshold: 120, forSeconds: 0, severity: 'warning', enabled: true });
    expect(h.getAlertRules).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('edits a rule and toggles another', async () => {
    const h = setup();
    await show(h.services);
    fireEvent.click(screen.getByRole('button', { name: 'Edit rule hot' }));
    await settle();
    change(/^Threshold/, '85');
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle();
    const edited = (h.saveConfigSection.mock.calls[0] as unknown as [string, { rules: Record<string, { threshold: number }> }])[1];
    expect(edited.rules['hot']?.threshold).toBe(85);
    fireEvent.click(screen.getByRole('switch', { name: 'Rule hot enabled' }));
    await settle();
    const toggled = (h.saveConfigSection.mock.calls[1] as unknown as [string, { rules: Record<string, { enabled: boolean }> }])[1];
    expect(toggled.rules['hot']?.enabled).toBe(true);
    expect(toggled.rules['receiver-lost']?.enabled).toBe(true);
  });

  it('shows the message of the server for an invalid threshold and keeps the form open', async () => {
    const h = setup(rules(), () => Promise.reject(refusal('alerts.rules.hot.threshold', 'unknown.code', 'Threshold must be between -40 and 150.')));
    await show(h.services);
    fireEvent.click(screen.getByRole('button', { name: 'Edit rule hot' }));
    await settle();
    change(/^Threshold/, '900');
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await settle();
    expect(screen.getByText('Threshold must be between -40 and 150.')).toBeTruthy();
    expect(screen.getByRole('dialog')).toBeTruthy();
  });

  it('reads again and warns when the configuration changed meanwhile', async () => {
    const h = setup(rules(), () => Promise.reject(new ApiClientError({ kind: 'api', code: 'config.conflict', message: 'Changed', status: 412, errorClass: 'conflict' })));
    await show(h.services);
    fireEvent.click(screen.getByRole('switch', { name: 'Rule hot enabled' }));
    await settle();
    expect(screen.getByText(/changed by someone else/)).toBeTruthy();
    expect(h.getAlertRules).toHaveBeenCalledTimes(2);
  });

  it('saves the noise settings with a quiet period', async () => {
    const h = setup();
    await show(h.services);
    change(/^Repeat interval/, '15');
    fireEvent.click(screen.getByRole('button', { name: 'Add quiet period' }));
    fireEvent.click(screen.getByLabelText('Sat'));
    fireEvent.click(screen.getByRole('button', { name: 'Save noise settings' }));
    await settle();
    const values = (h.saveConfigSection.mock.calls[0] as unknown as [string, { noise: { repeatIntervalMinutes: number; quietPeriods: { days: string[] }[] }; rules: object }])[1];
    expect(values.noise.repeatIntervalMinutes).toBe(15);
    expect(values.noise.quietPeriods[0]?.days).not.toContain('sat');
    expect(Object.keys(values.rules)).toHaveLength(2);
  });

  it('is read-only without the permission to change the configuration', async () => {
    const h = setup();
    await show(h.services, ['alerts.view']);
    expect(screen.queryByRole('button', { name: 'Add rule' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Edit rule/ })).toBeNull();
    expect(screen.queryByRole('switch')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Save noise settings' })).toBeNull();
    expect(screen.getByLabelText<HTMLInputElement>(/^Repeat interval/).disabled).toBe(true);
    expect(screen.getByText(/Changing them needs the permission/)).toBeTruthy();
  });

  it('has no accessibility violations and a Portuguese catalog', async () => {
    const h = setup();
    const { container, unmount } = await show(h.services);
    expect(await accessibilityViolations(container)).toEqual([]);
    unmount();
    await show(h.services, undefined, 'pt-BR');
    expect(screen.getByRole('heading', { name: 'Regras de alerta' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Adicionar regra' })).toBeTruthy();
  });
});
