// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { emailSettingsOf, type AlertChannelServices, type AlertChannelStatus, type AlertDeliveryOutcome } from '../../api/alerts';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { EmailPanel } from './EmailPanel';

const RULES = { hot: { source: 'system.temperature' } };
const REFUSED: AlertDeliveryOutcome = { at: '2026-12-23T10:00:00Z', delivered: false, error: 'authentication_failed', status: 535, attempts: 1, test: true };
const HELD: AlertChannelStatus = { channel: 'email', enabled: false, configured: true, secretSet: true, queued: 0, delivered: 2, failed: 0, dropped: 0, last: null };
const EMAIL = { enabled: false, host: 'smtp.example', port: 465, security: 'tls', username: 'station', from: 'station@mail.example', to: ['a@mail.example'], allowPrivate: false, minimumSeverity: 'warning' };

function setup(held: AlertChannelStatus = HELD) {
  const api = {
    getAlertChannels: vi.fn(() => Promise.resolve({ items: [held] })),
    getConfig: vi.fn(() => Promise.resolve({ revision: '9', restartPending: [], settings: { alerts: { rules: RULES, noise: {}, channels: { webhook: { enabled: false }, email: EMAIL } } } })),
    saveConfigSection: vi.fn(() => Promise.resolve({ revision: '10', changedSections: ['alerts'], restartPending: [], warnings: [] })),
    setAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'email', secretSet: true })),
    removeAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'email', secretSet: false })),
    testAlertChannel: vi.fn(() => Promise.resolve(REFUSED)),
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
      <EmailPanel services={services} />
    </TestProviders>,
  );
  await settle();
  return view;
}

async function press(name: string) {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
}

describe('EmailPanel', () => {
  it('reads the settings and shows the channel without a violation', async () => {
    expect(emailSettingsOf({ channels: { email: { ...EMAIL, security: 'ssl' } } })).toBeNull();
    expect(emailSettingsOf({ channels: { email: { ...EMAIL, to: 'a@b' } } })).toBeNull();
    const { container } = await show(setup().services);
    expect(screen.getByRole('switch', { name: 'Send alerts by e-mail' })).not.toBeChecked();
    expect(screen.getByLabelText(/^SMTP server/)).toHaveValue('smtp.example');
    expect(screen.getByLabelText(/^Recipients/)).toHaveValue('a@mail.example');
    expect(screen.getByText(/2 delivered/)).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('saves the server and the addresses beside the other channels', async () => {
    const h = setup();
    await show(h.services);
    fireEvent.click(screen.getByRole('switch', { name: 'Send alerts by e-mail' }));
    fireEvent.change(screen.getByLabelText(/^Port/), { target: { value: '587' } });
    fireEvent.change(screen.getByLabelText(/^Connection security/), { target: { value: 'starttls' } });
    fireEvent.change(screen.getByLabelText(/^User name/), { target: { value: '' } });
    fireEvent.change(screen.getByLabelText(/^Recipients/), { target: { value: ' a@mail.example, b@other.example;' } });
    await press('Save e-mail settings');
    const { username, ...rest } = EMAIL;
    expect(username).toBe('station');
    expect(h.api.saveConfigSection).toHaveBeenCalledWith(
      'alerts',
      { rules: RULES, noise: {}, channels: { webhook: { enabled: false }, email: { ...rest, enabled: true, port: 587, security: 'starttls', to: ['a@mail.example', 'b@other.example'] } } },
      '9',
    );
  });

  it('sends the password once, forgets it, and shows a refused sign-in with the SMTP code', async () => {
    const h = setup();
    await show(h.services);
    const field = screen.getByLabelText(/^Password/);
    expect(field).toHaveAttribute('type', 'password');
    fireEvent.change(field, { target: { value: 'pw abc' } });
    await press('Save password');
    expect(h.api.setAlertChannelSecret).toHaveBeenCalledWith('email', 'pw abc');
    expect(field).toHaveValue('');
    await press('Remove password');
    expect(h.api.removeAlertChannelSecret).toHaveBeenCalledWith('email');
    await press('Send a test e-mail');
    expect(h.api.testAlertChannel).toHaveBeenCalledWith('email');
    expect(screen.getByText(/refused the user name and password.*\(SMTP 535\)/)).toBeInTheDocument();
  });

  it('is in Portuguese', async () => {
    await show(setup().services, 'pt-BR');
    expect(screen.getByRole('button', { name: 'Enviar um e-mail de teste' })).toBeInTheDocument();
  });
});
