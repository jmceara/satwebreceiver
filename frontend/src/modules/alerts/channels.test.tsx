// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { isAlertChannels, webhookSettingsOf, type AlertChannelServices, type AlertChannelStatus, type AlertDeliveryOutcome } from '../../api/alerts';
import { ApiClientError } from '../../api/errors';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ChannelsPanel } from './ChannelsPanel';

const RULES = { hot: { source: 'system.temperature' } };
const OUTCOME: AlertDeliveryOutcome = { at: '2026-12-23T10:00:00Z', delivered: true, error: null, status: null, attempts: 1, test: true };

function status(extra: Partial<AlertChannelStatus> = {}): AlertChannelStatus {
  return { channel: 'webhook', enabled: false, configured: true, secretSet: false, queued: 0, delivered: 3, failed: 1, dropped: 0, last: null, ...extra };
}

function setup({ held = status(), webhook = {}, test }: { held?: AlertChannelStatus; webhook?: Record<string, unknown>; test?: () => Promise<AlertDeliveryOutcome> } = {}) {
  const settings = { enabled: false, url: 'https://hooks.example.org/a', allowPrivate: false, minimumSeverity: 'warning', headerName: 'Authorization', ...webhook };
  const api = {
    getAlertChannels: vi.fn(() => Promise.resolve({ items: [held] })),
    getConfig: vi.fn(() => Promise.resolve({ revision: '9', restartPending: [], settings: { alerts: { rules: RULES, noise: {}, channels: { webhook: settings } } } })),
    saveConfigSection: vi.fn(() => Promise.resolve({ revision: '10', changedSections: ['alerts'], restartPending: [], warnings: [] })),
    setAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'webhook', secretSet: true })),
    removeAlertChannelSecret: vi.fn(() => Promise.resolve({ channel: 'webhook', secretSet: false })),
    testAlertChannel: vi.fn(test ?? (() => Promise.resolve(OUTCOME))),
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
      <ChannelsPanel services={services} />
    </TestProviders>,
  );
  await settle();
  return view;
}

async function press(name: string) {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
}

describe('ChannelsPanel', () => {
  it('checks the answers of the server', () => {
    expect(isAlertChannels({ items: [status({ last: OUTCOME })] })).toBe(true);
    expect(isAlertChannels({ items: [{ ...status(), secretSet: 'x' }] })).toBe(false);
    expect(webhookSettingsOf({ channels: { webhook: { enabled: true } } })).toBeNull();
  });

  it('shows the channel off and what it did, without a violation', async () => {
    const h = setup({ held: status({ last: { ...OUTCOME, delivered: false, test: false, attempts: 4, error: 'server_failed', status: 503 } }) });
    const { container } = await show(h.services);
    expect(screen.getByRole('switch', { name: 'Send alerts through the webhook' })).not.toBeChecked();
    expect(screen.getByText(/3 delivered, 1 not delivered/)).toBeInTheDocument();
    expect(screen.getByText(/failed after 4 attempt\(s\)\. The server failed or asked to wait\. \(HTTP 503\)/)).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('saves the channel over the rules as they are', async () => {
    const h = setup();
    await show(h.services);
    fireEvent.click(screen.getByRole('switch', { name: 'Send alerts through the webhook' }));
    fireEvent.change(screen.getByLabelText(/^Address/), { target: { value: ' http://192.168.1.5/hook ' } });
    fireEvent.click(screen.getByRole('switch', { name: /^Allow an address on this computer/ }));
    await press('Save channel');
    expect(h.api.saveConfigSection).toHaveBeenCalledWith(
      'alerts',
      {
        rules: RULES,
        noise: {},
        channels: { webhook: { enabled: true, url: 'http://192.168.1.5/hook', allowPrivate: true, minimumSeverity: 'warning', headerName: 'Authorization' } },
      },
      '9',
    );
  });

  it('does not overwrite a channel that was changed meanwhile', async () => {
    const h = setup();
    await show(h.services);
    h.api.getConfig.mockImplementation(() =>
      Promise.resolve({
        revision: '11',
        restartPending: [],
        settings: { alerts: { rules: RULES, noise: {}, channels: { webhook: { enabled: true, url: 'https://other.example', allowPrivate: false, minimumSeverity: 'critical', headerName: 'X-Key' } } } },
      }),
    );
    await press('Save channel');
    expect(h.api.saveConfigSection).not.toHaveBeenCalled();
    expect(screen.getByText(/The current values are shown/)).toBeInTheDocument();
    expect(screen.getByLabelText(/^Address/)).toHaveValue('https://other.example');
  });

  it('sends the secret once, forgets it, and only says whether one is set', async () => {
    const h = setup({ held: status({ secretSet: true }) });
    await show(h.services);
    const field = screen.getByLabelText(/^Secret(?! header)/);
    expect(field).toHaveAttribute('type', 'password');
    expect(field).toHaveValue('');
    expect(screen.getByText('A secret is set.')).toBeInTheDocument();
    fireEvent.change(field, { target: { value: 'Bearer x' } });
    await press('Save secret');
    expect(h.api.setAlertChannelSecret).toHaveBeenCalledWith('webhook', 'Bearer x');
    expect(field).toHaveValue('');
    await press('Remove secret');
    expect(h.api.removeAlertChannelSecret).toHaveBeenCalledWith('webhook');
  });

  it('shows how a test ended and why it was refused', async () => {
    const h = setup();
    await show(h.services);
    await press('Send a test alert');
    expect(screen.getByText('The test alert was delivered.')).toBeInTheDocument();
    h.api.testAlertChannel.mockImplementation(() => Promise.resolve({ ...OUTCOME, delivered: false, error: 'destination_refused' }));
    await press('Send a test alert');
    expect(screen.getByText(/in the local network or reserved, and is not allowed/)).toBeInTheDocument();
    h.api.testAlertChannel.mockImplementation(() =>
      Promise.reject(new ApiClientError({ kind: 'api', code: 'alert.channel_test_running', message: 'x', status: 409, errorClass: 'conflict', fields: [] })),
    );
    await press('Send a test alert');
    expect(screen.getByText('A test of this channel is already running.')).toBeInTheDocument();
  });

  it('is in Portuguese', async () => {
    await show(setup().services, 'pt-BR');
    expect(screen.getByRole('heading', { name: 'Canais de entrega' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Enviar um alerta de teste' })).toBeInTheDocument();
  });
});
