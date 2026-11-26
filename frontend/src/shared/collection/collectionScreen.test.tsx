// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';

import { renderDescriptionInStyle } from '../../test/collection';
import { collectionFixture } from '../../test/collectionFixtures';
import { installMatchMedia } from '../../test/matchMedia';
import { accessibilityViolations } from '../../test/axe';
import { collectionIdPrefix, collectionPath, resolveRoute } from './CollectionScreen';

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

const list = () => screen.getByRole('list', { name: 'Fixture manager' });
const row = (name: RegExp) => within(list()).getByRole('button', { name });

describe('item routes', () => {
  it('builds and resolves the address of an item and a section', () => {
    expect(collectionPath('fixture-manager')).toBe('/fixture-manager');
    expect(collectionPath('fixture-manager', 'alpha', 'stages')).toBe('/fixture-manager/alpha/stages');
    const description = collectionFixture();
    expect(resolveRoute(description, undefined, undefined).item?.id).toBe('alpha');
    expect(resolveRoute(description, 'beta', undefined).section?.id).toBe('overview');
    expect(resolveRoute(description, 'gamma', undefined).item).toBeNull();
    expect(resolveRoute(description, 'alpha', 'nothing').section).toBeNull();
  });

  it('keeps the parts of a base that is a tab of a module, and plain element ids (task 341)', () => {
    expect(collectionPath('antenna-alignment/satellite')).toBe('/antenna-alignment/satellite');
    expect(collectionPath('antenna-alignment/satellite', 'my sat', 'elements')).toBe('/antenna-alignment/satellite/my%20sat/elements');
    expect(collectionIdPrefix('antenna-alignment/satellite')).toBe('collection-antenna-alignment-satellite');
    expect(collectionIdPrefix('fixture-manager')).toBe('collection-fixture-manager');
  });

  it('shows the first item when the route names none', () => {
    renderDescriptionInStyle(collectionFixture());
    expect(screen.getByRole('heading', { level: 1, name: 'Fixture manager' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'Alpha receiver' })).toBeInTheDocument();
    expect(row(/Alpha receiver/)).toHaveAttribute('aria-current', 'true');
    expect(screen.getByRole('tab', { name: 'Overview' })).toHaveAttribute('aria-selected', 'true');
  });

  it('opens an item and a section straight from the address', () => {
    renderDescriptionInStyle(collectionFixture(), { path: '/fixture-manager/alpha/stages' });
    expect(screen.getByRole('tab', { name: 'Stages' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('Demodulator')).toBeInTheDocument();
  });

  it('changes the address with the list and the tabs, and the back button returns', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture());
    fireEvent.click(row(/Beta receiver/));
    expect(router.state.location.pathname).toBe('/fixture-manager/beta');
    expect(screen.getByRole('heading', { level: 2, name: 'Beta receiver' })).toBeInTheDocument();
    fireEvent.click(row(/Alpha receiver/));
    fireEvent.click(screen.getByRole('tab', { name: 'History' }));
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/history');
    await act(async () => {
      await router.navigate(-1);
    });
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha');
    expect(screen.getByRole('tab', { name: 'Overview' })).toHaveAttribute('aria-selected', 'true');
  });

  it('shows the not found state for an unknown item or section, with a link to the list', () => {
    const { unmount } = renderDescriptionInStyle(collectionFixture(), { path: '/fixture-manager/gamma' });
    expect(screen.getByText('Nothing named “gamma” is listed here.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Show the list' })).toHaveAttribute('href', '/fixture-manager');
    unmount();
    renderDescriptionInStyle(collectionFixture(), { path: '/fixture-manager/alpha/nothing' });
    expect(screen.getByText('There is no section “nothing” here.')).toBeInTheDocument();
  });

  it('offers the add action of the screen in the list of the list + detail style', () => {
    let added = 0;
    renderDescriptionInStyle({
      ...collectionFixture(),
      add: {
        label: 'Add a fixture',
        onAdd: () => {
          added += 1;
        },
      },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Add a fixture' }));
    expect(added).toBe(1);
  });

  it('offers the add action when the screen has no item yet', () => {
    let added = 0;
    renderDescriptionInStyle({
      ...collectionFixture(),
      items: [],
      add: {
        label: 'Add a fixture',
        onAdd: () => {
          added += 1;
        },
      },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Add a fixture' }));
    expect(added).toBe(1);
  });

  it('says so when the screen has no item', () => {
    renderDescriptionInStyle({ ...collectionFixture(), items: [] });
    expect(screen.getByText('No items')).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Fixture manager' })).toBeNull();
  });
});

describe('the list + detail shell', () => {
  it('filters the list and counts the items', () => {
    renderDescriptionInStyle(collectionFixture());
    expect(screen.getByText('2 items')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('searchbox', { name: 'Filter items' }), { target: { value: 'beta' } });
    expect(within(list()).getAllByRole('button')).toHaveLength(1);
    fireEvent.change(screen.getByRole('searchbox', { name: 'Filter items' }), { target: { value: 'zzz' } });
    expect(screen.getByText('Nothing matches the filter.')).toBeInTheDocument();
  });

  it('draws the header, tag, actions, alert and its link', () => {
    renderDescriptionInStyle(collectionFixture());
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Stop' })).toHaveClass('button-primary');
    expect(screen.getByRole('button', { name: 'Restart' })).toBeInTheDocument();
    expect(screen.getByText('Low signal')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the beta item' })).toHaveAttribute('href', '/fixture-manager/beta');
  });

  it('moves between tabs with the arrow keys', () => {
    const { router } = renderDescriptionInStyle(collectionFixture());
    const overview = screen.getByRole('tab', { name: 'Overview' });
    overview.focus();
    fireEvent.keyDown(overview, { key: 'ArrowRight' });
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/settings');
    expect(screen.getByRole('tab', { name: 'Settings' })).toHaveFocus();
  });

  it('has no accessibility violations in both themes', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const { unmount } = renderDescriptionInStyle(collectionFixture(), { path: '/fixture-manager/alpha/settings', mode: 'advanced' });
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('unsaved changes', () => {
  const editGain = () => {
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain' }), { target: { value: '33' } });
  };

  it('asks before leaving the item and stays when told to', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { path: '/fixture-manager/alpha/settings', mode: 'simple' });
    editGain();
    fireEvent.click(row(/Beta receiver/));
    const dialog = await screen.findByRole('dialog', { name: 'Leave without saving?' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Stay' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/settings');
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('33');
  });

  it('asks before changing the section and leaves when told to', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { path: '/fixture-manager/alpha/settings', mode: 'simple' });
    editGain();
    fireEvent.click(screen.getByRole('tab', { name: 'Stages' }));
    const dialog = await screen.findByRole('dialog', { name: 'Leave without saving?' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Leave' }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/fixture-manager/alpha/stages');
    });
    fireEvent.click(screen.getByRole('tab', { name: 'Settings' }));
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('20');
  });

  it('asks on the back button too, and not when nothing changed', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { path: '/fixture-manager/alpha' });
    fireEvent.click(screen.getByRole('tab', { name: 'Settings' }));
    await act(async () => {
      await router.navigate(-1);
    });
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha');
    expect(screen.queryByRole('dialog')).toBeNull();
    fireEvent.click(screen.getByRole('tab', { name: 'Settings' }));
    editGain();
    await act(async () => {
      await router.navigate(-1);
    });
    expect(await screen.findByRole('dialog', { name: 'Leave without saving?' })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/settings');
  });
});
