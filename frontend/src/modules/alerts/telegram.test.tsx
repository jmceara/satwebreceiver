// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { telegramSettingsOf, type AlertChannelServices, type AlertChannelStatus, type AlertDeliveryOutcome } from '../../api/alerts';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { TelegramPanel } from './TelegramPanel';

const RULES = { hot: { source: 'system.temperature' } };
const OUTCOME: AlertDeliveryOutcome = { at: '2026-12-23T10:00:00Z', delivered: true, error: null, status: null, attempts: 1, test: true };
const HELD: AlertChannelStatus = { channel: 'telegram', enabled: false, configured: true, secretSet: false, queued: 0, delivered: 2, failed: 0, dropped: 0, last: null };

function setup(held: AlertChannelStatus = HELD) {
  const telegram = { enabled: false, chatId: '-100123', minimumSeverity: 'warning' };
  const api = {
    getAlertChannels: vi.fn(() => Promise.resolve({ items: [held] })),
    getConfig: vi.fn(() => Promise.resolve({ revision: '9', restartPending: [], settings: { alerts: { rules: RULES, noise: {}, channels: { webhook: { enabled: false }, telegram } } } })),
    saveConfigSection: vi.fn(() => Promise.resolve({ revision: '10', changedSections: ['alerts'], restartPending: [], warnings: [] })),
    setAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'telegram', secretSet: true })),
    removeAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'telegram', secretSet: false })),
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
      <TelegramPanel services={services} />
    </TestProviders>,
  );
  await settle();
  return view;
}

async function press(name: string) {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
}

describe('TelegramPanel', () => {
  it('reads the settings and shows the channel without a violation', async () => {
    expect(telegramSettingsOf({ channels: { telegram: { enabled: true } } })).toBeNull();
    const { container } = await show(setup().services);
    expect(screen.getByRole('switch', { name: 'Send alerts through Telegram' })).not.toBeChecked();
    expect(screen.getByLabelText(/^Chat/)).toHaveValue('-100123');
    expect(screen.getByText(/2 delivered/)).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('saves the chat beside the webhook settings', async () => {
    const h = setup();
    await show(h.services);
    fireEvent.click(screen.getByRole('switch', { name: 'Send alerts through Telegram' }));
    fireEvent.change(screen.getByLabelText(/^Chat/), { target: { value: ' @weather_group ' } });
    await press('Save Telegram settings');
    expect(h.api.saveConfigSection).toHaveBeenCalledWith(
      'alerts',
      { rules: RULES, noise: {}, channels: { webhook: { enabled: false }, telegram: { enabled: true, minimumSeverity: 'warning', chatId: '@weather_group' } } },
      '9',
    );
  });

  it('sends the token once, forgets it, and tests the channel', async () => {
    const h = setup({ ...HELD, secretSet: true });
    await show(h.services);
    const field = screen.getByLabelText(/^Bot token/);
    expect(field).toHaveAttribute('type', 'password');
    expect(screen.getByText('A bot token is set.')).toBeInTheDocument();
    fireEvent.change(field, { target: { value: '123:abc' } });
    await press('Save bot token');
    expect(h.api.setAlertChannelSecret).toHaveBeenCalledWith('telegram', '123:abc');
    expect(field).toHaveValue('');
    await press('Remove bot token');
    expect(h.api.removeAlertChannelSecret).toHaveBeenCalledWith('telegram');
    await press('Send a test message');
    expect(h.api.testAlertChannel).toHaveBeenCalledWith('telegram');
    expect(screen.getByText('The test alert was delivered.')).toBeInTheDocument();
  });

  it('is in Portuguese', async () => {
    await show(setup().services, 'pt-BR');
    expect(screen.getByRole('button', { name: 'Enviar uma mensagem de teste' })).toBeInTheDocument();
  });
});
