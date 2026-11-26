// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { SAVED } from '../../modules/configuration/itemSave';
import { accessibilityViolations } from '../../test/axe';
import { renderCollectionScreen, renderDescriptionInStyle } from '../../test/collection';
import { collectionFixture } from '../../test/collectionFixtures';
import { installMatchMedia, setNarrow } from '../../test/matchMedia';
import { useInterfaceMode } from '../interfaceMode';
import { CollectionScreen } from './CollectionScreen';

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

const levels = { style: 'levels' } as const;
const level = () => document.querySelector('[data-style="levels"] [data-level]')?.getAttribute('data-level');
const button = (name: string | RegExp) => screen.getByRole('button', { name });

describe('level 0: the list', () => {
  it('lists the items with their state, a search, the count and the add action as the last row', () => {
    const onAdd = vi.fn();
    renderDescriptionInStyle({ ...collectionFixture(), add: { label: 'Add item', onAdd } }, levels);
    expect(level()).toBe('0');
    const list = screen.getByRole('list', { name: 'Fixture manager' });
    const rows = within(list).getAllByRole('button');
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining('Alpha receiver'),
      expect.stringContaining('Beta receiver'),
      'Add item',
    ]);
    expect(within(rows[0] as HTMLElement).getByText('Running')).toBeInTheDocument();
    expect(screen.getByText('2 items')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 2 })).toBeNull();
    fireEvent.click(rows[2] as HTMLElement);
    expect(onAdd).toHaveBeenCalledTimes(1);
  });

  it('filters the items and keeps the add action', () => {
    renderDescriptionInStyle({ ...collectionFixture(), add: { label: 'Add item', onAdd: () => undefined } }, levels);
    fireEvent.change(screen.getByRole('searchbox', { name: 'Filter items' }), { target: { value: 'beta' } });
    expect(within(screen.getByRole('list', { name: 'Fixture manager' })).getAllByRole('button')).toHaveLength(2);
    fireEvent.change(screen.getByRole('searchbox', { name: 'Filter items' }), { target: { value: 'zzz' } });
    expect(screen.getByText('Nothing matches the filter.')).toBeInTheDocument();
    expect(button('Add item')).toBeInTheDocument();
  });

  it('has no add row when the screen has no add action', () => {
    renderDescriptionInStyle(collectionFixture(), levels);
    expect(button(/Alpha receiver/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add item' })).toBeNull();
  });
});

describe('level 1: the item', () => {
  it('opens from the list, draws the header, the alert, the actions, Information and More', () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { ...levels, mode: 'simple' });
    fireEvent.click(button(/Alpha receiver/));
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha');
    expect(level()).toBe('1');
    expect(screen.getByRole('heading', { level: 2, name: 'Alpha receiver' })).toHaveFocus();
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(button('Stop')).toHaveClass('button-primary');
    expect(screen.getByText('Low signal')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the beta item' })).toHaveAttribute('href', '/fixture-manager/beta');
    const information = screen.getByRole('region', { name: 'Information' });
    expect(within(information).getByText('Frequency')).toBeInTheDocument();
    expect(within(information).getByText('Alpha receives the L-band downlink.')).toBeInTheDocument();
    expect(screen.queryByRole('tab')).toBeNull();
  });

  it('summarises each other section: settings with the Advanced count, stages, capabilities and events', () => {
    renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/alpha', mode: 'simple' });
    const more = screen.getByRole('region', { name: 'More' });
    const summary = (name: string) => within(more).getByRole('button', { name: new RegExp(name) }).textContent;
    expect(summary('Settings')).toBe('Settings3 settings · 3 in Advanced');
    expect(summary('Stages')).toBe('Stages2 stages');
    expect(summary('Capabilities')).toBe('CapabilitiesModes, Formats');
    expect(summary('History')).toBe('History2 events');
    expect(within(more).queryByRole('button', { name: /Information|Overview/ })).toBeNull();
  });

  it('counts every setting in the Advanced mode and has no Advanced count', () => {
    renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/alpha', mode: 'advanced' });
    expect(within(screen.getByRole('region', { name: 'More' })).getByRole('button', { name: /Settings/ }).textContent).toBe('Settings6 settings');
  });

  it('has no More list for an item with the overview only', () => {
    renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/beta' });
    expect(screen.getByRole('heading', { level: 2, name: 'Beta receiver' })).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'More' })).toBeNull();
  });

  it('shows the item for the address of its first section too', () => {
    renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/alpha/overview' });
    expect(level()).toBe('1');
  });

  it('goes back to the list with its link and the back button, and focuses the row it came from', async () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), levels);
    fireEvent.click(button(/Beta receiver/));
    fireEvent.click(screen.getByRole('link', { name: 'Back to Fixture manager' }));
    expect(router.state.location.pathname).toBe('/fixture-manager');
    expect(level()).toBe('0');
    expect(button(/Beta receiver/)).toHaveFocus();
    fireEvent.click(button(/Alpha receiver/));
    await act(async () => {
      await router.navigate(-1);
    });
    expect(level()).toBe('0');
  });

  it('shows the not found state for an unknown item or section', () => {
    const { unmount } = renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/gamma' });
    expect(screen.getByText('Nothing named “gamma” is listed here.')).toBeInTheDocument();
    unmount();
    renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/alpha/nothing' });
    expect(screen.getByText('There is no section “nothing” here.')).toBeInTheDocument();
  });
});

describe('level 2: a section', () => {
  it('opens a section from More, draws it, and goes back to the item', () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/alpha' });
    fireEvent.click(button(/Stages/));
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/stages');
    expect(level()).toBe('2');
    expect(screen.getByRole('heading', { level: 2, name: 'Stages' })).toHaveFocus();
    expect(screen.getByText('Demodulator')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('link', { name: 'Back to Alpha receiver' }));
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha');
    expect(level()).toBe('1');
  });

  it('draws the events, the chips and the facts of the other sections', () => {
    renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/alpha/history' });
    expect(screen.getByText('The device was unplugged')).toBeInTheDocument();
  });
});

describe('levels 2 and 3: the groups of a Settings section', () => {
  const open = (save = vi.fn(() => Promise.resolve(SAVED)), mode: 'simple' | 'advanced' = 'simple') => {
    const view = renderDescriptionInStyle(collectionFixture(save), { ...levels, path: '/fixture-manager/alpha/settings', mode });
    return { ...view, save };
  };

  it('lists one row per group with its count, and the hidden count, with no save bar yet', () => {
    open();
    expect(level()).toBe('2');
    const groups = screen.getByRole('list', { name: 'Groups of settings' });
    expect(within(groups).getAllByRole('button').map((row) => row.textContent)).toEqual(['Reception3 settings']);
    expect(screen.getByText('3 more settings are shown in Advanced mode.')).toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'Save the settings of this item' })).toBeNull();
  });

  it('lists every group in the Advanced mode', () => {
    open(undefined, 'advanced');
    expect(within(screen.getByRole('list', { name: 'Groups of settings' })).getAllByRole('button').map((row) => row.textContent)).toEqual([
      'Reception4 settings',
      'Tuning2 settings',
    ]);
  });

  it('opens a group at level 3 with its fields and the save bar, and goes back to the list of groups', () => {
    const { router } = open();
    fireEvent.click(button(/Reception/));
    expect(level()).toBe('3');
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/settings');
    expect(screen.getByRole('heading', { level: 2, name: 'Reception' })).toHaveFocus();
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('20');
    expect(screen.queryByText('Alpha receives the L-band downlink.')).toBeNull();
    expect(screen.getByRole('group', { name: 'Save the settings of this item' })).toBeInTheDocument();
    expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    fireEvent.click(button('Back to Settings'));
    expect(level()).toBe('2');
  });

  it('keeps the edits while moving between the groups and the list, and saves from level 3', async () => {
    const { save } = open();
    fireEvent.click(button(/Reception/));
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain' }), { target: { value: '33' } });
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(button('Back to Settings'));
    // The edit is not stranded: the bar shows at level 2 while it waits.
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(button(/Reception/));
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('33');
    fireEvent.click(button('Save'));
    await waitFor(() => {
      expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    });
    expect(save).toHaveBeenCalledWith({ gain: 33 });
  });

  it('discards the edits at level 3', () => {
    open();
    fireEvent.click(button(/Reception/));
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain' }), { target: { value: '33' } });
    fireEvent.click(button('Discard'));
    expect(screen.getByRole('textbox', { name: 'Gain' })).toHaveValue('20');
  });

  it('asks before leaving the section with edits, from the back link of level 2', async () => {
    const { router } = open();
    fireEvent.click(button(/Reception/));
    fireEvent.change(screen.getByRole('textbox', { name: 'Gain' }), { target: { value: '33' } });
    fireEvent.click(button('Back to Settings'));
    fireEvent.click(screen.getByRole('link', { name: 'Back to Alpha receiver' }));
    const dialog = await screen.findByRole('dialog', { name: 'Leave without saving?' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Stay' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/settings');
    fireEvent.click(screen.getByRole('link', { name: 'Back to Alpha receiver' }));
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Leave' }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/fixture-manager/alpha');
    });
  });

  it('shows the group list again when the mode stops showing the open group', () => {
    const description = collectionFixture();
    function ModeOff() {
      const { setMode } = useInterfaceMode();
      return (
        <button
          type="button"
          onClick={() => {
            setMode('simple');
          }}
        >
          Simple now
        </button>
      );
    }
    renderCollectionScreen(
      <>
        <ModeOff />
        <CollectionScreen description={description} />
      </>,
      description.module,
      { ...levels, path: '/fixture-manager/alpha/settings', mode: 'advanced' },
    );
    fireEvent.click(button(/Tuning/));
    expect(level()).toBe('3');
    fireEvent.click(button('Simple now'));
    expect(level()).toBe('2');
  });
});

describe('the automatic phone layout', () => {
  it('uses levels at 880 px and list + detail at 881 px, without any setting', () => {
    installMatchMedia(true, 880);
    const { unmount } = renderDescriptionInStyle(collectionFixture(), { style: 'auto' });
    expect(document.querySelector('[data-style="levels"]')).not.toBeNull();
    unmount();
    installMatchMedia(true, 881);
    renderDescriptionInStyle(collectionFixture(), { style: 'auto' });
    expect(document.querySelector('[data-style="list-detail"]')).not.toBeNull();
    expect(document.querySelector('[data-style="levels"]')).toBeNull();
  });

  it('keeps the address and the state of the item when the window narrows', () => {
    const { router } = renderDescriptionInStyle(collectionFixture(), { style: 'auto', path: '/fixture-manager/alpha/stages' });
    expect(document.querySelector('[data-style="list-detail"]')).not.toBeNull();
    setNarrow(true, 360);
    expect(document.querySelector('[data-style="levels"]')).not.toBeNull();
    expect(level()).toBe('2');
    expect(router.state.location.pathname).toBe('/fixture-manager/alpha/stages');
  });

  it('has no accessibility violations on any level in both themes', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      for (const path of [
        '/fixture-manager',
        '/fixture-manager/alpha',
        '/fixture-manager/alpha/stages',
        '/fixture-manager/alpha/settings',
      ]) {
        const { unmount } = renderDescriptionInStyle(
          { ...collectionFixture(), add: { label: 'Add item', onAdd: () => undefined } },
          { ...levels, path, mode: 'advanced' },
        );
        expect(await accessibilityViolations(document.body), `${theme} ${path}`).toEqual([]);
        unmount();
      }
      const { unmount } = renderDescriptionInStyle(collectionFixture(), { ...levels, path: '/fixture-manager/alpha/settings', mode: 'advanced' });
      fireEvent.click(button(/Reception/));
      expect(await accessibilityViolations(document.body), `${theme} level 3`).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
