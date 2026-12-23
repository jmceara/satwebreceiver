// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ntfySettingsOf, type AlertChannelServices, type AlertChannelStatus, type AlertDeliveryOutcome } from '../../api/alerts';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { NtfyPanel } from './NtfyPanel';

const RULES = { hot: { source: 'system.temperature' } };
const OUTCOME: AlertDeliveryOutcome = { at: '2026-12-23T10:00:00Z', delivered: true, error: null, status: null, attempts: 1, test: true };
const HELD: AlertChannelStatus = { channel: 'ntfy', enabled: false, configured: true, secretSet: false, queued: 0, delivered: 2, failed: 0, dropped: 0, last: null };

function setup(held: AlertChannelStatus = HELD) {
  const ntfy = { enabled: false, url: 'https://ntfy.example', topic: 'my_topic', allowPrivate: false, minimumSeverity: 'warning' };
  const api = {
    getAlertChannels: vi.fn(() => Promise.resolve({ items: [held] })),
    getConfig: vi.fn(() => Promise.resolve({ revision: '9', restartPending: [], settings: { alerts: { rules: RULES, noise: {}, channels: { webhook: { enabled: false }, ntfy } } } })),
    saveConfigSection: vi.fn(() => Promise.resolve({ revision: '10', changedSections: ['alerts'], restartPending: [], warnings: [] })),
    setAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'ntfy', secretSet: true })),
    removeAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'ntfy', secretSet: false })),
    testAlertChannel: vi.fn(() => Promise.resolve(OUTCOME)),
  };
  return { api, services: { api } as unknown as AlertChannelServices };
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 30; i += 1) await Promise.resolve();
  });

async function show(services: AlertChannelServices, language?: 'pt-BR') {
  const view = render(
    <TestProviders language={language}>
      <NtfyPanel services={services} />
    </TestProviders>,
  );
  await settle();
  return view;
}

async function press(name: string) {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
}

describe('NtfyPanel', () => {
  it('reads the settings and shows the channel without a violation', async () => {
    expect(ntfySettingsOf({ channels: { ntfy: { enabled: true } } })).toBeNull();
    const { container } = await show(setup().services);
    expect(screen.getByRole('switch', { name: 'Send alerts through ntfy' })).not.toBeChecked();
    expect(screen.getByLabelText(/^Server/)).toHaveValue('https://ntfy.example');
    expect(screen.getByLabelText(/^Topic/)).toHaveValue('my_topic');
    expect(screen.getByText(/2 delivered/)).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('saves the server and topic beside the webhook settings', async () => {
    const h = setup();
    await show(h.services);
    fireEvent.click(screen.getByRole('switch', { name: 'Send alerts through ntfy' }));
    fireEvent.change(screen.getByLabelText(/^Topic/), { target: { value: ' other-1 ' } });
    await press('Save ntfy settings');
    expect(h.api.saveConfigSection).toHaveBeenCalledWith(
      'alerts',
      { rules: RULES, noise: {}, channels: { webhook: { enabled: false }, ntfy: { enabled: true, minimumSeverity: 'warning', allowPrivate: false, url: 'https://ntfy.example', topic: 'other-1' } } },
      '9',
    );
  });

  it('sends the token once, forgets it, and tests the channel', async () => {
    const h = setup({ ...HELD, secretSet: true });
    await show(h.services);
    const field = screen.getByLabelText(/^Access token/);
    expect(field).toHaveAttribute('type', 'password');
    expect(screen.getByText('An access token is set.')).toBeInTheDocument();
    fireEvent.change(field, { target: { value: 'tk_abc' } });
    await press('Save access token');
    expect(h.api.setAlertChannelSecret).toHaveBeenCalledWith('ntfy', 'tk_abc');
    expect(field).toHaveValue('');
    await press('Remove access token');
    expect(h.api.removeAlertChannelSecret).toHaveBeenCalledWith('ntfy');
    await press('Send a test notification');
    expect(h.api.testAlertChannel).toHaveBeenCalledWith('ntfy');
    expect(screen.getByText('The test alert was delivered.')).toBeInTheDocument();
  });

  it('is in Portuguese', async () => {
    await show(setup().services, 'pt-BR');
    expect(screen.getByRole('button', { name: 'Enviar uma notificação de teste' })).toBeInTheDocument();
  });
});
