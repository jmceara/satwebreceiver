// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { UiPreferencesClient } from '../../api/uiPreferences';
import { PermissionsProvider, PERMISSIONS } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { accessibilityViolations } from '../../test/axe';
import { PreferencesContext, PreferencesService } from '../preferences';
import { DashboardEngine } from './DashboardEngine';
import { TEST_REGISTRY, TEST_STYLE } from './testing';

const DEFAULTS = { dashboardStyle: 'widgets-story', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant: 'story' };

interface Server {
  revision: number;
  preferences: Record<string, unknown> | null;
  puts: Record<string, unknown>[];
  stale: number;
}

function fakeServer(): { server: Server; client: UiPreferencesClient } {
  const server: Server = { revision: 0, preferences: null, puts: [], stale: 0 };
  const client: UiPreferencesClient = {
    getUiPreferences: () => Promise.resolve({ revision: server.revision, updatedAt: null, preferences: server.preferences, defaults: DEFAULTS }),
    saveUiPreferences: (document, revision) => {
      server.puts.push(document as Record<string, unknown>);
      if (server.stale > 0) {
        server.stale -= 1;
        return Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'preferences.stale_revision',
            message: 'stale',
            status: 409,
            body: { error: { code: 'preferences.stale_revision' }, revision: server.revision, preferences: server.preferences },
          }),
        );
      }
      server.revision = revision + 1;
      server.preferences = document as Record<string, unknown>;
      return Promise.resolve({ revision: server.revision, updatedAt: 'now' });
    },
  };
  return { server, client };
}

function setViewport(width: number, height = 900) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: height });
}

/** A computer screen: the grid has a width the pointer arithmetic can use (12 columns of 80 px and 16 px gaps). */
function measureGrid(width = 12 * 80 + 11 * 16) {
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const isGrid = this.classList.contains('widget-grid');
    return { x: 0, y: 0, left: 0, top: 0, right: isGrid ? width : 0, bottom: 0, width: isGrid ? width : 0, height: 0, toJSON: () => ({}) };
  });
}

function pointerSupport() {
  HTMLElement.prototype.setPointerCapture = vi.fn();
  HTMLElement.prototype.releasePointerCapture = vi.fn();
  HTMLElement.prototype.hasPointerCapture = vi.fn(() => true);
}

async function mount(options: { service?: PreferencesService | null; granted?: readonly string[]; mode?: 'simple' | 'advanced' } = {}) {
  const granted = new Set<string>(options.granted ?? PERMISSIONS);
  const view = render(
    <TestProviders mode={options.mode}>
      <MemoryRouter>
        <PermissionsProvider granted={granted}>
          {options.service === undefined || options.service === null ? (
            <DashboardEngine style={TEST_STYLE} registry={TEST_REGISTRY} />
          ) : (
            <PreferencesContext.Provider value={options.service}>
              <DashboardEngine style={TEST_STYLE} registry={TEST_REGISTRY} />
            </PreferencesContext.Provider>
          )}
        </PermissionsProvider>
      </MemoryRouter>
    </TestProviders>,
  );
  await screen.findByTestId('probe-a');
  return view;
}

const grid = () => document.querySelector<HTMLElement>('.widget-grid') as HTMLElement;
const place = (id: string) => (document.querySelector(`[data-widget-id="${id}"]`) as HTMLElement).style.gridColumn + ' | ' + (document.querySelector(`[data-widget-id="${id}"]`) as HTMLElement).style.gridRow;

beforeEach(() => {
  window.localStorage.clear();
  setViewport(1440);
  pointerSupport();
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('the widget grid', () => {
  it('draws the default layout of the style, each widget in its own box with a title', async () => {
    await mount();
    expect(screen.getByTestId('probe-a')).toHaveTextContent('probe a pc a1');
    expect(place('a')).toBe('1 / span 6 | 1 / span 4');
    expect(place('b')).toBe('7 / span 6 | 1 / span 4');
    expect(place('c')).toBe('1 / span 12 | 5 / span 3');
    expect(grid().style.gridTemplateColumns).toBe('repeat(12, minmax(0px, 1fr))');
    expect(grid().style.gridAutoRows).toBe('minmax(42px, auto)');
    expect(screen.getAllByRole('heading', { level: 2 }).length).toBeGreaterThanOrEqual(3);
  });

  it('is one widget per row on a phone, in reading order, one column while editing, and six columns on a tablet', async () => {
    setViewport(390, 844);
    const { unmount } = await mount();
    expect(document.querySelector('.widgets')).toHaveAttribute('data-device', 'phone');
    expect(grid().style.gridTemplateColumns).toBe('repeat(2, minmax(0px, 1fr))');
    expect(['a', 'b', 'c'].map((id) => place(id).split(' | ')[0])).toEqual(['1 / span 2', '1 / span 2', '1 / span 2']);
    expect(['a', 'b', 'c'].map((id) => place(id).split(' | ')[1])).toEqual(['1 / span 3', '4 / span 3', '7 / span 3']);
    fireEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    expect(grid().style.gridTemplateColumns).toBe('repeat(1, minmax(0px, 1fr))');
    unmount();
    setViewport(820, 1180);
    await mount();
    expect(grid().style.gridTemplateColumns).toBe('repeat(6, minmax(0px, 1fr))');
  });

  it('shows the standard state of a widget that is not implemented and leaves out what the user may not see', async () => {
    const view = await mount({ granted: PERMISSIONS.filter((permission) => permission !== 'alerts.view') });
    expect(view.container.querySelector('[data-widget-type="secret"]')).toBeNull();
    // `future` is not on the default page: add it from the picker, where it is listed with its state.
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add widget' }));
    const dialog = screen.getByRole('dialog');
    const item = within(dialog).getByText('Signal chain').closest('li') as HTMLElement;
    expect(within(item).getByText('Not Implemented')).toBeInTheDocument();
    expect(within(item).getByRole('button', { name: 'Add' })).toBeDisabled();
  });

  it('keeps one failing widget from breaking the page', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    // The page of the style has no broken widget: add one through a stored layout.
    const { client } = fakeServer();
    const service = new PreferencesService({ client });
    await service.attach('ana');
    service.update({
      dashboards: {
        'widgets-story': {
          pages: {
            main: {
              widgets: [
                { id: 'a', type: 'probe', version: 1, options: { label: 'A' } },
                { id: 'x', type: 'broken', version: 1, options: {} },
              ],
              grids: { pc: [{ id: 'a', x: 0, y: 0, w: 6, h: 4 }, { id: 'x', x: 6, y: 0, w: 6, h: 4 }] },
            },
          },
        },
      },
    });
    await mount({ service });
    expect(await screen.findByText('This widget stopped working')).toBeInTheDocument();
    expect(screen.getByTestId('probe-a')).toBeInTheDocument();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('keeps an unknown widget saved by another version without drawing it, and lists it in the picker', async () => {
    const { client } = fakeServer();
    const service = new PreferencesService({ client });
    await service.attach('ana');
    service.update({
      dashboards: {
        'widgets-story': {
          pages: {
            main: {
              widgets: [
                { id: 'a', type: 'probe', version: 1, options: {} },
                { id: 'z', type: 'from-the-future', version: 4, options: {} },
              ],
              grids: { pc: [{ id: 'a', x: 0, y: 0, w: 6, h: 4 }, { id: 'z', x: 6, y: 0, w: 6, h: 4 }] },
            },
          },
        },
      },
    });
    await mount({ service });
    expect(document.querySelector('[data-widget-id="z"]')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add widget' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Not available in this version')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(screen.getByTestId('probe-a')).toBeInTheDocument();
  });

  it('leaves out an advanced widget in the Simple mode and says so in the picker', async () => {
    const { client } = fakeServer();
    const service = new PreferencesService({ client });
    await service.attach('ana');
    service.update({
      dashboards: {
        'widgets-story': {
          pages: {
            main: {
              widgets: [
                { id: 'a', type: 'probe', version: 1, options: {} },
                { id: 'v', type: 'advanced', version: 1, options: {} },
              ],
              grids: { pc: [{ id: 'a', x: 0, y: 0, w: 6, h: 4 }, { id: 'v', x: 6, y: 0, w: 6, h: 4 }] },
            },
          },
        },
      },
    });
    const { unmount } = await mount({ service });
    expect(document.querySelector('[data-widget-id="v"]')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add widget' }));
    expect(screen.getByText('1 widget that the Advanced mode shows is not listed here.')).toBeInTheDocument();
    unmount();
    await mount({ service, mode: 'advanced' });
    expect(document.querySelector('[data-widget-id="v"]')).not.toBeNull();
  });
});

describe('edit mode', () => {
  it('moves a widget with the arrow keys, announces it, and saves it for the user at Done', async () => {
    const { client, server } = fakeServer();
    const service = new PreferencesService({ client });
    await service.attach('ana');
    await mount({ service });
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    const handleOfA = document.querySelector<HTMLElement>('[data-handle="a"]') as HTMLElement;
    expect(handleOfA).toHaveAccessibleDescription(/arrow key/);
    handleOfA.focus();
    fireEvent.keyDown(handleOfA, { key: 'ArrowRight' });
    expect(document.querySelector('.widgets-live')).toHaveTextContent(/column 2, row 1\./);
    fireEvent.keyDown(handleOfA, { key: 'Enter' });
    await userEvent.click(screen.getByRole('button', { name: 'Done' }));
    await waitFor(() => { expect(server.puts).toHaveLength(1); });
    const saved = (server.puts[0]?.['dashboards'] as Record<string, { pages: { main: { grids: { pc: { id: string; y: number }[] } } } }>)['widgets-story'];
    expect(saved?.pages.main.grids.pc.find((entry) => entry.id === 'a')).toMatchObject({ x: 1, y: 0 });
    expect(await screen.findByText('Saved')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Done' })).toBeNull();
  });

  it('cancels a keyboard move with Escape', async () => {
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    const handle = document.querySelector<HTMLElement>('[data-handle="a"]') as HTMLElement;
    handle.focus();
    const before = place('a');
    fireEvent.keyDown(handle, { key: 'ArrowRight' });
    expect(place('a')).not.toBe(before);
    fireEvent.keyDown(handle, { key: 'Escape' });
    expect(place('a')).toBe(before);
    expect(document.querySelector('.widgets-live')).toHaveTextContent('change cancelled');
  });

  it('resizes with a touch drag of the corner and never below the minimum size', async () => {
    measureGrid();
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    const corner = document.querySelector<HTMLElement>('[data-resize="a"]') as HTMLElement;
    // 96 px is one column plus its gap, 60 px one row plus its gap.
    fireEvent.pointerDown(corner, { pointerId: 7, pointerType: 'touch', clientX: 500, clientY: 200, button: 0 });
    fireEvent.pointerMove(corner, { pointerId: 7, pointerType: 'touch', clientX: 500 + 2 * 96, clientY: 200 + 2 * 60 });
    expect(place('a')).toBe('1 / span 8 | 1 / span 6');
    fireEvent.pointerUp(corner, { pointerId: 7, pointerType: 'touch', clientX: 500 + 2 * 96, clientY: 200 + 2 * 60 });
    expect(place('a')).toBe('1 / span 8 | 1 / span 6');
    fireEvent.pointerDown(corner, { pointerId: 8, pointerType: 'touch', clientX: 900, clientY: 400, button: 0 });
    fireEvent.pointerMove(corner, { pointerId: 8, pointerType: 'touch', clientX: 0, clientY: 0 });
    fireEvent.pointerUp(corner, { pointerId: 8, pointerType: 'touch' });
    expect(place('a')).toBe('1 / span 2 | 1 / span 2');
  });

  it('keeps the boxes in their order in the document while a pointer drags, so the handle keeps the pointer', async () => {
    measureGrid();
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    const order = () => [...document.querySelectorAll('[data-widget-id]')].map((element) => element.getAttribute('data-widget-id'));
    const before = order();
    const handle = document.querySelector<HTMLElement>('[data-handle="a"]') as HTMLElement;
    fireEvent.pointerDown(handle, { pointerId: 3, pointerType: 'mouse', clientX: 10, clientY: 10, button: 0 });
    fireEvent.pointerMove(handle, { pointerId: 3, pointerType: 'mouse', clientX: 10, clientY: 900 });
    expect(place('a')).not.toBe('1 / span 6 | 1 / span 4');
    expect(order()).toEqual(before);
    fireEvent.pointerUp(handle, { pointerId: 3, pointerType: 'mouse', clientX: 10, clientY: 900 });
    // Dropped: the document follows the reading order again.
    expect(order()).not.toEqual(before);
  });

  it('drags by the handle with a pointer and pushes the others down', async () => {
    measureGrid();
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    const handle = document.querySelector<HTMLElement>('[data-handle="a"]') as HTMLElement;
    fireEvent.pointerDown(handle, { pointerId: 1, pointerType: 'mouse', clientX: 10, clientY: 10, button: 0 });
    fireEvent.pointerMove(handle, { pointerId: 1, pointerType: 'mouse', clientX: 10 + 6 * 96, clientY: 10 });
    fireEvent.pointerUp(handle, { pointerId: 1, pointerType: 'mouse' });
    expect(place('a').startsWith('7 / span 6')).toBe(true);
    // `b` was pushed out of its place and the grid has no overlap.
    expect(place('b')).not.toBe('7 / span 6 | 1 / span 4');
  });

  it('on a phone changes the order and the height, and does not offer a width', async () => {
    setViewport(390, 844);
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    expect(screen.getByText(/On a phone the width is fixed/)).toBeInTheDocument();
    const [, laterOfA] = within(document.querySelector('[data-widget-id="a"]') as HTMLElement).getAllByRole('button').filter((button) => /earlier|later/.test(button.getAttribute('aria-label') ?? ''));
    await userEvent.click(laterOfA as HTMLElement);
    expect(['b', 'a', 'c'].map((id) => place(id).split(' | ')[1])).toEqual(['1 / span 3', '4 / span 3', '7 / span 3']);
    const corner = document.querySelector<HTMLElement>('[data-resize="c"]') as HTMLElement;
    corner.focus();
    fireEvent.keyDown(corner, { key: 'ArrowRight' });
    fireEvent.keyDown(corner, { key: 'ArrowDown' });
    fireEvent.keyDown(corner, { key: 'Enter' });
    expect(place('c')).toBe('1 / span 1 | 7 / span 4');
  });

  it('hides, undoes, redoes, adds from the picker and removes', async () => {
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(within(document.querySelector('[data-widget-id="c"]') as HTMLElement).getByRole('button', { name: /^Hide / }));
    expect(document.querySelector('[data-widget-id="c"]')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(document.querySelector('[data-widget-id="c"]')).not.toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Redo' }));
    expect(document.querySelector('[data-widget-id="c"]')).toBeNull();
    // The hidden widget is the first thing the picker lists.
    await userEvent.click(screen.getByRole('button', { name: 'Add widget' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Show' }));
    expect(document.querySelector('[data-widget-id="c"]')).not.toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Add widget' }));
    await userEvent.click(within(screen.getByRole('tab', { name: 'All' }).closest('.widget-picker') as HTMLElement).getByRole('tab', { name: 'All' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByRole('searchbox'), 'notices');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    const added = document.querySelector('[data-widget-id="u-1"]') as HTMLElement;
    expect(added).not.toBeNull();
    await userEvent.click(within(added).getByRole('button', { name: /^Remove / }));
    expect(document.querySelector('[data-widget-id="u-1"]')).toBeNull();
  });

  it('opens the options panel built from the option schema of the widget', async () => {
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(within(document.querySelector('[data-widget-id="a"]') as HTMLElement).getByRole('button', { name: /^Options of / }));
    const dialog = screen.getByRole('dialog');
    const field = within(dialog).getByLabelText('Measurement');
    await userEvent.clear(field);
    await userEvent.type(field, 'Bad Name');
    expect(within(dialog).getByText(/Use a measurement name/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Apply' })).toBeDisabled();
    await userEvent.clear(field);
    await userEvent.type(field, 'pipeline.mer_db');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Apply' }));
    expect(screen.getByTestId('probe-a')).toHaveTextContent('pipeline.mer_db');
  });

  it('applies a preset after a confirmation, and resets to the default of the style', async () => {
    await mount();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add widget' }));
    await userEvent.click(screen.getByRole('tab', { name: 'Presets' }));
    await userEvent.click(within(screen.getByRole('dialog')).getAllByRole('button', { name: 'Apply' })[2] as HTMLElement);
    const confirmation = screen.getByRole('dialog');
    expect(within(confirmation).getByText('Replace the layout with the Minimal preset?')).toBeInTheDocument();
    await userEvent.click(within(confirmation).getByRole('button', { name: 'Apply' }));
    expect(document.querySelector('[data-widget-id="a"]')).toBeNull();
    expect(document.querySelector('[data-widget-id="b"]')).not.toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Reset layout' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Reset' }));
    expect(document.querySelector('[data-widget-id="a"]')).not.toBeNull();
    expect(document.querySelector('[data-widget-id="c"]')).not.toBeNull();
  });

  it('guards unsaved changes: Cancel asks first, and an edit that changed nothing leaves at once', async () => {
    const { client, server } = fakeServer();
    const service = new PreferencesService({ client });
    await service.attach('ana');
    await mount({ service });
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(within(document.querySelector('[data-widget-id="c"]') as HTMLElement).getByRole('button', { name: /^Hide / }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    const dialog = screen.getByRole('dialog', { name: 'Discard the changes?' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Keep editing' }));
    expect(document.querySelector('[data-widget-id="c"]')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Discard' }));
    expect(document.querySelector('[data-widget-id="c"]')).not.toBeNull();
    expect(server.puts).toHaveLength(0);
  });

  it('asks which layout to keep when two devices changed the same style', async () => {
    const { client, server } = fakeServer();
    const service = new PreferencesService({ client });
    await service.attach('ana');
    await mount({ service });
    server.stale = 2;
    await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
    await userEvent.click(within(document.querySelector('[data-widget-id="c"]') as HTMLElement).getByRole('button', { name: /^Hide / }));
    await userEvent.click(screen.getByRole('button', { name: 'Done' }));
    expect(await screen.findByText('Changed on another device')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Keep mine' }));
    await waitFor(() => { expect(screen.queryByText('Changed on another device')).toBeNull(); });
    expect(server.puts.length).toBeGreaterThanOrEqual(3);
  });

  it('has no accessibility violations in edit mode and in the picker, in both themes', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset['theme'] = theme;
      const { unmount } = await mount();
      await userEvent.click(screen.getByRole('button', { name: 'Edit dashboard' }));
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      await userEvent.click(screen.getByRole('button', { name: 'Add widget' }));
      expect(await accessibilityViolations(document.body), `${theme} picker`).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset['theme'];
  });
});

