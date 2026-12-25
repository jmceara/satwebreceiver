// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { api } from '../api';
import type { SystemInfo } from '../api/types';
import { TestProviders } from '../test/providers';
import { RailFooter } from './RailFooter';
import { RELEASE_NOTES_URL } from './VersionLink';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('menu footer version', () => {
  it('shows the build number returned by the API, the single source of the number (task 436)', async () => {
    const info = { name: 'SatWebReceiver', version: '0.1.0', build: { number: 1427, revision: 'abc1234', kind: 'local' } } as SystemInfo;
    vi.spyOn(api, 'getSystemInfo').mockResolvedValue(info);
    render(
      <TestProviders>
        <RailFooter collapsed={false} />
      </TestProviders>,
    );
    expect(await screen.findByText(`Version ${__APP_VERSION__}.1427`)).toBeInTheDocument();
  });

  it('opens the notes of the versions in another tab, without telling where it came from (task 141)', () => {
    vi.spyOn(api, 'getSystemInfo').mockReturnValue(new Promise(() => undefined));
    const { rerender } = render(
      <TestProviders>
        <RailFooter collapsed={false} />
      </TestProviders>,
    );
    const link = screen.getByRole('link', { name: /Version .*Release notes/ });
    expect(link).toHaveAttribute('href', RELEASE_NOTES_URL);
    expect(link).toHaveAttribute('target', '_blank');
    expect(link).toHaveAttribute('rel', 'noopener noreferrer');
    // The icons-only menu hides the text: no link the keyboard would reach without showing it.
    rerender(
      <TestProviders>
        <RailFooter collapsed />
      </TestProviders>,
    );
    expect(screen.queryByRole('link', { name: /Release notes/ })).not.toBeInTheDocument();
  });

  it('shows only MAJOR.MINOR.PATCH while the API has not answered', () => {
    vi.spyOn(api, 'getSystemInfo').mockReturnValue(new Promise(() => undefined));
    render(
      <TestProviders>
        <RailFooter collapsed={false} />
      </TestProviders>,
    );
    expect(screen.getByText(`Version ${__APP_VERSION__}`)).toBeInTheDocument();
  });
});
