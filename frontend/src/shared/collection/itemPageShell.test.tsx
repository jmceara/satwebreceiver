// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { SAVED } from '../../modules/configuration/itemSave';
import { accessibilityViolations } from '../../test/axe';
import { renderDescriptionInStyle } from '../../test/collection';
import { collectionFixture } from '../../test/collectionFixtures';
import { installMatchMedia, setNarrow } from '../../test/matchMedia';

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

const style = { style: 'item-page' } as const;
const view = () => document.querySelector('[data-style="item-page"]')?.getAttribute('data-view');
const list = () => screen.getByRole('list', { name: 'Fixture manager' });
const row = (text: RegExp) => within(list()).getByRole('button', { name: text });

describe('the list', () => {
  it('is the view of an address with no item: a row per item with its summary in one line, the state and a chevron', () => {
    renderDescriptionInStyle(collectionFixture(), style);
    expect(view()).toBe('list');
    const rows = within(list()).getAllByRole('button');
    expect(rows).toHaveLength(2);
    const first = rows[0] as HTMLElement;
    expect(within(first).getByText('Alpha receiver')).toBeInTheDocument();
    expect(within(first).getByText('A receiver with every kind of section.')).toBeInTheDocument();
    expect(within(first).getByText('L-band')).toHaveClass('page-row-summary');
    expect(within(first).getByText('Running')).toBeInTheDocument();
    expect(first.querySelector('.icon')).not.toBeNull();
    expect(screen.getByText('2 items')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 2 })).toBeNull();
    expect(screen.queryByRole('tab')).toBeNull();
  });

  it('puts the summary columns on one line, joined, leaving empty values out', () => {
    const description = collectionFixture();
    renderDescriptionInStyle(
      {
        ...description,
        summaryColumns: [
          { id: 'band', label: 'Band' },
          { id: 'driver', label: 'Driver' },
          { id: 'empty', label: 'Empty' },
        ],
        items: description.items.map((item) => ({ ...item, summary: { band: 'L-band', driver: 'airspy', empty: '' } })),
      },
      style,
    );
    expect(screen.getAllByText('L-band · airspy')).toHaveLength(2);
  });

  it('offers the add action', () => {
    const onAdd = vi.fn();
    renderDescriptionInStyle({ ...collectionFixture(), add: { label: 'Add item', onAdd } }, style);
    fireEvent.click(screen.getByRole('button', { name: 'Add item' }));
    expect(onAdd).toHaveBeenCalledTimes(1);
  });

  it('opens an item on its own page, the address follows, and the heading takes the focus', () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), style);
    fireEvent.click(row(/Beta receiver/));
    expect(router.state.location.pathname).toBe('/fixture-manager/beta');
    expect(view()).toBe('page');
    expect(screen.getByRole('heading', { level: 2, name: 'Beta receiver' })).toHaveFocus();
  });
});

describe('the page of an item', () => {
  it('draws the back link, the large name, the state, the tag, the actions, the alert and the tabs on one surface', () => {
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha' });
    expect(view()).toBe('page');
    expect(document.querySelectorAll('.collection-surface')).toHaveLength(1);
    expect(screen.getByRole('link', { name: 'Back to Fixture manager' })).toHaveAttribute('href', '/fixture-manager');
    expect(screen.getByRole('heading', { level: 2, name: 'Alpha receiver' })).toBeInTheDocument();
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Stop' })).toHaveClass('button-primary');
    expect(screen.getByText('Low signal')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the beta item' })).toHaveAttribute('href', '/fixture-manager/beta');
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['Overview', 'Settings', 'Stages', 'Capabilities', 'History']);
    expect(screen.getByText('Alpha receives the L-band downlink.')).toBeInTheDocument();
  });

  it('goes back to the list with the link and the back button, and the row it came from takes the focus', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), style);
    fireEvent.click(row(/Beta receiver/));
    fireEvent.click(screen.getByRole('link', { name: 'Back to Fixture manager' }));
    expect(router.state.location.pathname).toBe('/fixture-manager');
    expect(view()).toBe('list');
    expect(row(/Beta receiver/)).toHaveFocus();
    fireEvent.click(row(/Alpha receiver/));
    await act(async () => {
      await router.navigate(-1);
    });
    expect(view()).toBe('list');
    expect(row(/Alpha receiver/)).toHaveFocus();
  });

  it('does not take the focus when the page is the first thing drawn', () => {
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha' });
    expect(screen.getByRole('heading', { level: 2, name: 'Alpha receiver' })).not.toHaveFocus();
  });

  it('changes the address with the tabs', () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha' });
    fireEvent.click(screen.getByRole('tab', { name: 'Stages' }));
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/stages');
    expect(screen.getByText('Demodulator')).toBeInTheDocument();
  });

  it('shows the not found state for an unknown item or section, with a link to the list', () => {
    const { unmount } = renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/gamma' });
    expect(screen.getByText('Nothing named “gamma” is listed here.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Show the list' })).toHaveAttribute('href', '/fixture-manager');
    unmount();
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha/nothing' });
    expect(screen.getByText('There is no section “nothing” here.')).toBeInTheDocument();
  });
});

describe('the groups of a Settings section', () => {
  const open = (mode: 'simple' | 'advanced', save = vi.fn(() => Promise.resolve(SAVED))) => {
    const view = renderDescriptionInStyle(collectionFixture(save), { ...style, path: '/fixture-manager/alpha/settings', mode });
    return { ...view, save };
  };
  const groups = () => screen.getByRole('navigation', { name: 'Groups of settings' });

  it('lists the groups with their field count and the line of what only Advanced shows, and one group beside it', () => {
    open('simple');
    expect(within(groups()).getAllByRole('button').map((pick) => pick.textContent)).toEqual(['Reception3 settings']);
    expect(within(groups().parentElement as HTMLElement).getByText('3 more settings are shown in Advanced mode.')).toBeInTheDocument();
    expect(screen.getAllByText('3 more settings are shown in Advanced mode.')).toHaveLength(1);
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('20');
    expect(screen.queryByRole('textbox', { name: 'Label' })).toBeNull();
  });

  it('lists every group in the Advanced mode and shows the chosen one only', () => {
    open('advanced');
    expect(within(groups()).getAllByRole('button').map((pick) => pick.textContent)).toEqual(['Reception4 settings', 'Tuning2 settings']);
    expect(within(groups()).getByRole('button', { name: /Reception/ })).toHaveAttribute('aria-current', 'true');
    expect(screen.queryByText(/more settings? (is|are) shown/)).toBeNull();
    expect(screen.getByRole('textbox', { name: 'Gain' })).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: 'Label' })).toBeNull();
    fireEvent.click(within(groups()).getByRole('button', { name: /Tuning/ }));
    expect(within(groups()).getByRole('button', { name: /Tuning/ })).toHaveAttribute('aria-current', 'true');
    expect(screen.getByRole('textbox', { name: 'Label' })).toHaveValue('roof');
    expect(screen.queryByRole('textbox', { name: 'Gain' })).toBeNull();
  });

  it('keeps the edits while another group is shown and saves them with the bar under the surface', async () => {
    const { save } = open('advanced');
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain' }), { target: { value: '33' } });
    fireEvent.click(within(groups()).getByRole('button', { name: /Tuning/ }));
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(within(groups()).getByRole('button', { name: /Reception/ }));
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('33');
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    });
    expect(save).toHaveBeenCalledWith({ gain: 33 });
  });

  it('becomes a choice above the fields below 640 px', () => {
    installMatchMedia(true, 360);
    open('advanced');
    expect(screen.queryByRole('navigation', { name: 'Groups of settings' })).toBeNull();
    const choice = screen.getByRole('combobox', { name: 'Group' });
    expect(within(choice).getAllByRole('option').map((option) => option.textContent)).toEqual([
      'Reception · 4 settings',
      'Tuning · 2 settings',
    ]);
    fireEvent.change(choice, { target: { value: 'tuning' } });
    expect(screen.getByRole('textbox', { name: 'Label' })).toHaveValue('roof');
    expect(screen.queryByRole('textbox', { name: 'Gain' })).toBeNull();
  });

  it('turns the list into a choice and back when the window crosses 640 px', () => {
    installMatchMedia(true, 700);
    open('simple');
    expect(screen.getByRole('navigation', { name: 'Groups of settings' })).toBeInTheDocument();
    setNarrow(true, 639);
    expect(screen.getByRole('combobox', { name: 'Group' })).toBeInTheDocument();
    expect(screen.getByText('3 more settings are shown in Advanced mode.')).toBeInTheDocument();
    setNarrow(true, 700);
    expect(screen.getByRole('navigation', { name: 'Groups of settings' })).toBeInTheDocument();
  });
});

describe('accessibility', () => {
  it('has no violations on the list and on the page, in both themes', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      for (const path of ['/fixture-manager', '/fixture-manager/alpha', '/fixture-manager/alpha/settings']) {
        const { unmount } = renderDescriptionInStyle(
          { ...collectionFixture(), add: { label: 'Add item', onAdd: () => undefined } },
          { ...style, path, mode: 'advanced' },
        );
        expect(await accessibilityViolations(document.body), `${theme} ${path}`).toEqual([]);
        unmount();
      }
    }
    delete document.documentElement.dataset.theme;
  });
});
