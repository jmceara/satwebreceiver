// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { SAVED } from '../../modules/configuration/itemSave';
import { renderDescriptionInStyle } from '../../test/collection';
import { collectionFixture } from '../../test/collectionFixtures';
import { installMatchMedia } from '../../test/matchMedia';
import type { LayoutStyle } from '../layoutStyle';

/**
 * What every style must do the same (docs/frontend/layout-styles.md#tests): the items and their states, the header,
 * the alert and its link, the actions, a section, the Simple and Advanced settings with the hidden count, the save
 * and discard of one item, the unsaved-changes prompt and the address. The styles differ in the arrangement only.
 */
const STYLES: readonly LayoutStyle[] = ['list-detail', 'table-panel', 'item-page', 'levels'];

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

describe.each(STYLES)('the %s style', (style) => {
  const render = (path: string, mode: 'simple' | 'advanced' = 'simple', save = vi.fn(() => Promise.resolve(SAVED))) => ({
    ...renderDescriptionInStyle(collectionFixture(save), { style, path, mode }),
    save,
  });
  /** Levels shows the groups as rows first; the other styles already show a group. */
  const reachGain = () => {
    if (style === 'levels') fireEvent.click(screen.getByRole('button', { name: /Reception/ }));
  };

  it('lists the items with their states', () => {
    render('/fixture-manager');
    expect(document.querySelector(`[data-style="${style}"]`)).not.toBeNull();
    expect(screen.getAllByText(/Alpha receiver/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/Beta receiver/).length).toBeGreaterThan(0);
    expect(screen.getAllByText('Running').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Unsupported').length).toBeGreaterThan(0);
  });

  it('draws the header of an item with its tag, actions, alert and the link of the alert', () => {
    render('/fixture-manager/alpha');
    expect(screen.getByRole('heading', { level: 2, name: 'Alpha receiver' })).toBeInTheDocument();
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Stop' })).toHaveClass('button-primary');
    expect(screen.getByRole('button', { name: 'Restart' })).toBeInTheDocument();
    expect(screen.getByText('Low signal')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the beta item' })).toHaveAttribute('href', '/fixture-manager/beta');
  });

  it('draws a section and keeps the address', () => {
    const { router } = render('/fixture-manager/alpha/stages');
    expect(screen.getByText('Demodulator')).toBeInTheDocument();
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/stages');
  });

  it('counts the settings only Advanced shows, and shows none of the line in Advanced', () => {
    const { unmount } = render('/fixture-manager/alpha/settings', 'simple');
    expect(screen.getByText('3 more settings are shown in Advanced mode.')).toBeInTheDocument();
    unmount();
    render('/fixture-manager/alpha/settings', 'advanced');
    expect(screen.queryByText(/more settings? (is|are) shown in Advanced mode/)).toBeNull();
  });

  it('saves and discards the settings of one item', async () => {
    const { save } = render('/fixture-manager/alpha/settings');
    reachGain();
    const gain = () => screen.getByRole('textbox', { name: 'Gain' });
    fireEvent.change(gain(), { target: { value: '33' } });
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Discard' }));
    expect(gain()).toHaveValue('20');
    fireEvent.change(gain(), { target: { value: '33' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    });
    expect(save).toHaveBeenCalledWith({ gain: 33 });
  });

  it('asks before leaving the item with unsaved edits, and not otherwise', async () => {
    const { router } = render('/fixture-manager/alpha/settings');
    await act(async () => {
      await router.navigate('/fixture-manager/beta');
    });
    expect(screen.queryByRole('dialog', { name: 'Leave without saving?' })).toBeNull();
    await act(async () => {
      await router.navigate('/fixture-manager/alpha/settings');
    });
    reachGain();
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain' }), { target: { value: '33' } });
    act(() => {
      void router.navigate('/fixture-manager/beta');
    });
    const dialog = await screen.findByRole('dialog', { name: 'Leave without saving?' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Stay' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Leave without saving?' })).toBeNull();
    });
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/settings');
  });

  it('shows the not found state for an unknown item', () => {
    render('/fixture-manager/gamma');
    expect(screen.getByText('Nothing named “gamma” is listed here.')).toBeInTheDocument();
  });
});
