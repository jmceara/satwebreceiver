// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { SAVED } from '../../modules/configuration/itemSave';
import { accessibilityViolations } from '../../test/axe';
import { renderDescriptionInStyle } from '../../test/collection';
import { collectionFixture } from '../../test/collectionFixtures';
import { installMatchMedia } from '../../test/matchMedia';
import { needsAttention, quickAction } from './TablePanelShell';
import type { ScreenDescription } from './types';

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

const style = { style: 'table-panel' } as const;
const table = () => screen.getByRole('table', { name: 'Fixture manager' });
const name = (text: string) => within(table()).getByRole('button', { name: text });
const panel = () => screen.getByRole('dialog', { name: 'Alpha receiver' });

/** The fixture with a quick action on the first item, the way the Pipeline Manager marks *Start*. */
function withQuick(onAct = vi.fn(), disabled = false): ScreenDescription {
  const description = collectionFixture();
  const [first, ...rest] = description.items;
  if (first === undefined) throw new Error('fixture without items');
  return {
    ...description,
    items: [{ ...first, actions: [...(first.actions ?? []), { id: 'start', label: 'Start', onAct, quick: true, disabled }] }, ...rest],
  };
}

describe('the table', () => {
  it('draws one row per item: state, name and description, the summary columns and the open button', () => {
    renderDescriptionInStyle(collectionFixture(), style);
    expect(document.querySelector('[data-style="table-panel"]')).not.toBeNull();
    expect(within(table()).getAllByRole('columnheader').map((header) => header.textContent)).toEqual(['State', 'Name', 'Band', 'Open']);
    const rows = within(table()).getAllByRole('row').slice(1);
    expect(rows).toHaveLength(2);
    expect(within(rows[0] as HTMLElement).getByText('Running')).toBeInTheDocument();
    expect(within(rows[0] as HTMLElement).getByText('A receiver with every kind of section.')).toBeInTheDocument();
    expect(within(rows[0] as HTMLElement).getByText('L-band')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('—')).toBeInTheDocument();
    expect(screen.getByText('2 items')).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('is not a list of clickable rows: the name and the open button are buttons', () => {
    renderDescriptionInStyle(collectionFixture(), style);
    expect(name('Alpha receiver').tagName).toBe('BUTTON');
    expect(within(table()).getByRole('button', { name: 'Open Alpha receiver' })).toBeInTheDocument();
    expect(within(table()).getAllByRole('row')[1]).not.toHaveAttribute('onclick');
  });

  it('searches by name and description', () => {
    renderDescriptionInStyle(collectionFixture(), style);
    fireEvent.change(screen.getByRole('searchbox', { name: 'Filter items' }), { target: { value: 'not here' } });
    expect(within(table()).getAllByRole('row')).toHaveLength(2);
    expect(name('Beta receiver')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('searchbox', { name: 'Filter items' }), { target: { value: 'zzz' } });
    expect(screen.getByText('Nothing matches the filter.')).toBeInTheDocument();
  });

  it('filters the items that need attention and counts both views', () => {
    const description = collectionFixture();
    expect(needsAttention(description.items[0] as never)).toBe(true);
    expect(needsAttention(description.items[1] as never)).toBe(false);
    renderDescriptionInStyle(description, style);
    const all = screen.getByRole('button', { name: /^All/ });
    const attention = screen.getByRole('button', { name: /^Needs attention/ });
    expect(all).toHaveTextContent('2');
    expect(attention).toHaveTextContent('1');
    expect(all).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(attention);
    expect(attention).toHaveAttribute('aria-pressed', 'true');
    expect(within(table()).getAllByRole('row')).toHaveLength(2);
    expect(name('Alpha receiver')).toBeInTheDocument();
    fireEvent.click(all);
    expect(within(table()).getAllByRole('row')).toHaveLength(3);
  });

  it('counts a warning, an error and an alert that is not just information as needing attention', () => {
    const [alpha, beta] = collectionFixture().items;
    if (alpha === undefined || beta === undefined) throw new Error('fixture without items');
    expect(needsAttention({ ...beta, state: { name: 'Warning', reason: 'x' } })).toBe(true);
    expect(needsAttention({ ...beta, state: { name: 'Error' } })).toBe(true);
    expect(needsAttention({ ...beta, alert: { tone: 'error', title: 'x', text: 'y' } })).toBe(true);
    expect(needsAttention({ ...alpha, alert: { tone: 'info', title: 'x', text: 'y' }, state: { name: 'Running' } })).toBe(false);
  });

  it('offers the add action of the screen', () => {
    const onAdd = vi.fn();
    renderDescriptionInStyle({ ...collectionFixture(), add: { label: 'Add item', onAdd } }, style);
    fireEvent.click(screen.getByRole('button', { name: 'Add item' }));
    expect(onAdd).toHaveBeenCalledTimes(1);
  });

  it('has no quick column unless the description marks a quick action', () => {
    renderDescriptionInStyle(collectionFixture(), style);
    expect(quickAction(collectionFixture().items[0] as never)).toBeUndefined();
    expect(within(table()).queryByRole('button', { name: /^Stop|^Restart/ })).toBeNull();
  });

  it('draws the quick action on its row, acts without opening the item and honours disabled', () => {
    const onAct = vi.fn();
    const { router, unmount } = renderDescriptionInStyle(withQuick(onAct), style);
    const start = within(table()).getByRole('button', { name: 'Start Alpha receiver' });
    expect(start).toHaveTextContent('Start');
    fireEvent.click(start);
    expect(onAct).toHaveBeenCalledTimes(1);
    expect(router.state.location.pathname).toBe('/fixture-manager');
    expect(screen.queryByRole('dialog')).toBeNull();
    unmount();
    renderDescriptionInStyle(withQuick(onAct, true), style);
    expect(within(table()).getByRole('button', { name: 'Start Alpha receiver' })).toBeDisabled();
  });

  it('shows the not found state for an unknown item, with a link to the list', () => {
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/gamma' });
    expect(screen.getByText('Nothing named “gamma” is listed here.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Show the list' })).toHaveAttribute('href', '/fixture-manager');
    expect(screen.queryByRole('table')).toBeNull();
  });
});

describe('the side panel', () => {
  it('opens from the name and from the open button, and the address follows', () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), style);
    fireEvent.click(name('Beta receiver'));
    expect(router.state.location.pathname).toBe('/fixture-manager/beta');
    expect(screen.getByRole('dialog', { name: 'Beta receiver' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    fireEvent.click(within(table()).getByRole('button', { name: 'Open Alpha receiver' }));
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha');
    expect(panel()).toBeInTheDocument();
  });

  it('draws the header, the alert and its link, the actions and the sections as a segmented control', () => {
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha' });
    const dialog = panel();
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(within(dialog).getByRole('heading', { level: 2, name: 'Alpha receiver' })).toBeInTheDocument();
    expect(within(dialog).getByText('Active')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Stop' })).toHaveClass('button-primary');
    expect(within(dialog).getByText('Low signal')).toBeInTheDocument();
    expect(within(dialog).getByRole('link', { name: 'Open the beta item' })).toHaveAttribute('href', '/fixture-manager/beta');
    expect(within(dialog).getAllByRole('tab').map((tab) => tab.textContent)).toEqual([
      'Overview',
      'Settings',
      'Stages',
      'Capabilities',
      'History',
    ]);
    expect(within(dialog).getByText('Alpha receives the L-band downlink.')).toBeInTheDocument();
    expect(document.querySelector('.collection-segmented')).not.toBeNull();
  });

  it('opens an item and a section straight from the address, and a section changes the address', () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha/stages' });
    expect(screen.getByRole('tab', { name: 'Stages' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('Demodulator')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'History' }));
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/history');
    expect(screen.getByText('The device was unplugged')).toBeInTheDocument();
  });

  it('says so when the section does not exist', () => {
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha/nothing' });
    expect(within(panel()).getByText('There is no section “nothing” here.')).toBeInTheDocument();
  });

  it('puts the focus inside and keeps Tab and Shift+Tab inside', () => {
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha' });
    const dialog = panel();
    const close = within(dialog).getByRole('button', { name: 'Close' });
    expect(close).toHaveFocus();
    fireEvent.keyDown(close, { key: 'Tab', shiftKey: true });
    expect(dialog.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).not.toBe(close);
    const last = document.activeElement as HTMLElement;
    fireEvent.keyDown(last, { key: 'Tab' });
    expect(close).toHaveFocus();
  });

  it.each([
    ['the X', () => fireEvent.click(screen.getByRole('button', { name: 'Close' }))],
    ['Escape', () => fireEvent.keyDown(screen.getByRole('dialog', { name: 'Beta receiver' }), { key: 'Escape' })],
    ['the dimmed backdrop', () => fireEvent.mouseDown(document.querySelector('.side-panel-backdrop') as Element)],
  ])('closes with %s and the focus returns to the row', async (_label, close) => {
    const { router } = renderDescriptionInStyle(collectionFixture(), style);
    fireEvent.click(name('Beta receiver'));
    expect(screen.getByRole('dialog', { name: 'Beta receiver' })).toBeInTheDocument();
    act(() => {
      close();
    });
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(router.state.location.pathname).toBe('/fixture-manager');
    expect(name('Beta receiver')).toHaveFocus();
  });

  it('does not close when the click starts inside the panel', () => {
    renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha' });
    fireEvent.mouseDown(panel());
    expect(panel()).toBeInTheDocument();
  });

  it('closes with the back button and the focus returns to the row', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), style);
    fireEvent.click(name('Alpha receiver'));
    await act(async () => {
      await router.navigate(-1);
    });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(name('Alpha receiver')).toHaveFocus();
  });
});

describe('unsaved changes in the panel', () => {
  const editGain = () => {
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain' }), { target: { value: '33' } });
  };

  it('asks before closing with edits, stays when told to and leaves when told to', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { ...style, path: '/fixture-manager/alpha/settings', mode: 'simple' });
    editGain();
    fireEvent.keyDown(panel(), { key: 'Escape' });
    const dialog = await screen.findByRole('dialog', { name: 'Leave without saving?' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Stay' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Leave without saving?' })).toBeNull();
    });
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/settings');
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('33');
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    fireEvent.click(within(await screen.findByRole('dialog', { name: 'Leave without saving?' })).getByRole('button', { name: 'Leave' }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/fixture-manager');
    });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('saves and discards from the bar of the panel', async () => {
    const save = vi.fn(() => Promise.resolve(SAVED));
    renderDescriptionInStyle(collectionFixture(save), { ...style, path: '/fixture-manager/alpha/settings', mode: 'simple' });
    editGain();
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Discard' }));
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('20');
    editGain();
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    });
    expect(save).toHaveBeenCalledWith({ gain: 33 });
  });
});

describe('accessibility', () => {
  it('has no violations with the table and with the panel open, in both themes', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      for (const path of ['/fixture-manager', '/fixture-manager/alpha/settings']) {
        const { unmount } = renderDescriptionInStyle(
          { ...withQuick(), add: { label: 'Add item', onAdd: () => undefined } },
          { ...style, path, mode: 'advanced' },
        );
        expect(await accessibilityViolations(document.body), `${theme} ${path}`).toEqual([]);
        unmount();
      }
    }
    delete document.documentElement.dataset.theme;
  });
});
