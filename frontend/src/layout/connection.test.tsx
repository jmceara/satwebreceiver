// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { connectionFromState } from '../api/connection';
import { fakeSocketClient, TestProviders } from '../test/providers';
import { expectAccessibleInBothThemes } from '../test/themes';
import { ConnectionIndicator } from './ConnectionIndicator';

describe('connectionFromState', () => {
  it('maps the client states to the three conditions and to stale', () => {
    expect(connectionFromState('open')).toEqual({ status: 'connected', stale: false });
    expect(connectionFromState('connecting')).toEqual({ status: 'reconnecting', stale: false });
    expect(connectionFromState('reconnecting')).toEqual({ status: 'reconnecting', stale: true });
    expect(connectionFromState('closed')).toEqual({ status: 'disconnected', stale: true });
  });
});

describe('ConnectionIndicator', () => {
  it('shows connected, reconnecting and disconnected as text with an icon', () => {
    const client = fakeSocketClient('open');
    const { container } = render(
      <TestProviders socketClient={client}>
        <ConnectionIndicator />
      </TestProviders>,
    );
    const indicator = screen.getByRole('status', { name: 'Connection to the application' });
    expect(indicator).toHaveTextContent('Connected');
    expect(container.querySelector('.connection svg')).not.toBeNull();
    expect(indicator).toHaveClass('connected');

    act(() => {
      client.setState('reconnecting');
    });
    expect(indicator).toHaveTextContent('Reconnecting');
    expect(indicator).toHaveClass('reconnecting');
    expect(indicator).toHaveAttribute('title', 'Real-time values are outdated until the connection returns.');

    act(() => {
      client.setState('closed');
    });
    expect(indicator).toHaveTextContent('Disconnected');
    expect(indicator).toHaveClass('disconnected');

    act(() => {
      client.setState('open');
    });
    expect(indicator).toHaveTextContent('Connected');
    expect(indicator).not.toHaveAttribute('title', 'Real-time values are outdated until the connection returns.');
  });

  it('is in Brazilian Portuguese', () => {
    render(
      <TestProviders language="pt-BR" socketClient={fakeSocketClient('reconnecting')}>
        <ConnectionIndicator />
      </TestProviders>,
    );
    expect(screen.getByRole('status', { name: 'Conexão com a aplicação' })).toHaveTextContent('Reconectando');
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders socketClient={fakeSocketClient('closed')}>
        <ConnectionIndicator />
      </TestProviders>,
    );
  });
});
