// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { reportRateLimited } from '../api/rateLimitEvents';
import { I18nProvider } from '../i18n/I18nProvider';
import { accessibilityViolations } from '../test/axe';
import { RateLimitNotice } from './RateLimitNotice';

afterEach(() => {
  vi.useRealTimers();
});

describe('the rate limit notice (task 121)', () => {
  it('appears when a request is limited, counts down, merges repeats and goes away', () => {
    vi.useFakeTimers();
    render(
      <I18nProvider initialLanguage="en">
        <RateLimitNotice />
      </I18nProvider>,
    );
    expect(screen.queryByRole('status')).toBeNull();
    act(() => {
      reportRateLimited(3);
      reportRateLimited(2);
    });
    expect(screen.getAllByRole('status')).toHaveLength(1);
    expect(screen.getByRole('status')).toHaveTextContent('Pages are updated again in 3 seconds.');
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(screen.getByRole('status')).toHaveTextContent('in 1 second.');
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('speaks Brazilian Portuguese and has no automated accessibility violations', async () => {
    const { container } = render(
      <I18nProvider initialLanguage="pt-BR">
        <RateLimitNotice />
      </I18nProvider>,
    );
    act(() => {
      reportRateLimited(5);
    });
    expect(screen.getByRole('status')).toHaveTextContent('Requisições demais');
    expect(screen.getByRole('status')).toHaveTextContent('em 5 segundos.');
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});
