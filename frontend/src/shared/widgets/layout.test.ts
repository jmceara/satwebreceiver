// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import example from '../../../../docs/frontend/schemas/ui-preferences.example.json';
import { overlaps } from './grid';
import {
  addInstance,
  displayGrid,
  gridOf,
  hidePlace,
  hiddenOn,
  materialize,
  movePlace,
  nextInstanceId,
  orderPlace,
  removeInstance,
  resizePlace,
  resolvePage,
  sanitizeDashboard,
  sanitizePage,
  showPlace,
  toStored,
  type EditContext,
} from './layout';
import { createRegistry, migrateInstance, normalizeOptions, sizesFor, visibilityOf } from './registry';
import { instance, pageOf, TEST_REGISTRY, TEST_STYLE } from './testing';
import { COLUMNS, type PageLayout, type WidgetDefinition } from './types';

const sizeOf = (_id: string, deviceClass: 'pc' | 'tablet' | 'phone') => sizesFor(4, 3, 2, 2)[deviceClass];
const context: EditContext = { sizeOf, ignored: new Set() };

const base = (): PageLayout => TEST_STYLE.presets.owner['main'] as PageLayout;

function valid(page: PageLayout) {
  for (const deviceClass of ['pc', 'tablet', 'phone'] as const) {
    const places = gridOf(page, deviceClass, sizeOf);
    const ids = places.map((place) => place.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const place of places) {
      expect(page.widgets.some((widget) => widget.id === place.id)).toBe(true);
      expect(place.x + place.w).toBeLessThanOrEqual(COLUMNS[deviceClass]);
    }
    for (const [index, a] of places.entries()) for (const b of places.slice(index + 1)) expect(overlaps(a, b)).toBe(false);
  }
}

describe('what is stored and what is drawn', () => {
  it('follows the shipped default until the person edits a page', () => {
    const page = resolvePage(TEST_STYLE, TEST_REGISTRY, undefined, 'main', 'owner');
    expect(page.widgets.map((widget) => widget.id)).toEqual(['a', 'b', 'c']);
    expect(resolvePage(TEST_STYLE, TEST_REGISTRY, undefined, 'main', 'minimal').widgets.map((widget) => widget.id)).toEqual(['b']);
    expect(resolvePage(TEST_STYLE, TEST_REGISTRY, { preset: 'operator', pages: {} }, 'main', 'owner').widgets.map((widget) => widget.id)).toEqual(['a']);
  });

  it('stores only the pages that differ from the default of the preset', () => {
    const draft = materialize(TEST_STYLE, TEST_REGISTRY, undefined, 'owner');
    expect(toStored(TEST_STYLE, TEST_REGISTRY, draft, 'owner')).toBeUndefined();
    const edited = { pages: { main: movePlace(draft.pages['main'] as PageLayout, 'pc', context, 'a', 6, 0) } };
    const stored = toStored(TEST_STYLE, TEST_REGISTRY, edited, 'owner');
    expect(Object.keys(stored?.pages ?? {})).toEqual(['main']);
    // An applied preset is kept even when its pages are the default ones.
    expect(toStored(TEST_STYLE, TEST_REGISTRY, { preset: 'owner', pages: draft.pages }, 'owner')).toEqual({ preset: 'owner', pages: {} });
  });

  it('keeps an unknown widget type in the page and does not draw it', () => {
    const page = sanitizePage({
      widgets: [
        { id: 'a', type: 'probe', version: 1, options: {} },
        { id: 'x', type: 'from-the-future', version: 3, options: { q: 1 } },
      ],
      grids: { pc: [{ id: 'a', x: 0, y: 0, w: 4, h: 3 }, { id: 'x', x: 4, y: 0, w: 4, h: 3 }] },
    }) as PageLayout;
    expect(page.widgets).toHaveLength(2);
    expect(visibilityOf(TEST_REGISTRY.get('from-the-future'), { mode: 'advanced', can: () => true })).toBe('unknown');
    expect(displayGrid(gridOf(page, 'pc', sizeOf), new Set(['x'])).map((place) => place.id)).toEqual(['a']);
  });

  it('refuses what is not a page and repairs what can be repaired', () => {
    expect(sanitizePage('x')).toBeNull();
    expect(sanitizePage({ widgets: 1, grids: {} })).toBeNull();
    const page = sanitizePage({
      widgets: [
        { id: 'a', type: 'probe', version: 1 },
        { id: 'a', type: 'probe', version: 1 },
        { id: 'B!', type: 'probe', version: 1 },
        { id: 'c', type: '<b>', version: 1 },
        { id: 'd', type: 'probe', version: 0 },
      ],
      grids: { pc: [{ id: 'a', x: 20, y: 0, w: 30, h: 1 }, { id: 'zz', x: 0, y: 0, w: 1, h: 2 }], tablet: 'x' },
    }) as PageLayout;
    expect(page.widgets.map((widget) => widget.id)).toEqual(['a']);
    expect(page.grids.pc).toEqual([{ id: 'a', x: 0, y: 0, w: 12, h: 2 }]);
    expect(page.grids.tablet).toBeUndefined();
    valid(page);
    expect(sanitizeDashboard({ pages: { main: 'no', 'Bad Name': {} } })).toEqual({ pages: {} });
    expect(sanitizeDashboard(null)).toBeUndefined();
  });

  it('reads the documented example of the preference schema', () => {
    for (const [name, dashboard] of Object.entries(example.dashboards)) {
      const read = sanitizeDashboard(dashboard);
      expect(read, name).toBeDefined();
      // A `null` preset means the same as an absent one.
      const { preset, ...rest } = dashboard as { preset?: string | null };
      expect(JSON.parse(JSON.stringify(read))).toEqual(preset === null || preset === undefined ? rest : dashboard);
    }
  });
});

describe('options and versions', () => {
  const definition: WidgetDefinition<never> = {
    ...(TEST_REGISTRY.get('probe') as WidgetDefinition<never>),
    version: 2,
    options: [
      { kind: 'choice', key: 'kind', labelKey: 'widgets.options.kind', default: 'line', choices: [{ value: 'line', labelKey: 'widgets.options.choice.line' }, { value: 'area', labelKey: 'widgets.options.choice.area' }] },
      { kind: 'number', key: 'n', labelKey: 'widgets.options.kind', min: 1, max: 5, default: 3 },
      { kind: 'flag', key: 'f', labelKey: 'widgets.options.kind', default: true },
      { kind: 'seriesList', key: 'names', labelKey: 'widgets.options.series', max: 2, default: [] },
    ],
    migrate: (from, options) => (from === 1 ? { kind: (options as { style?: string }).style ?? 'line' } : null),
  };
  const registry = createRegistry([definition]);

  it('keeps valid values, replaces invalid ones with the default and drops other keys', () => {
    expect(normalizeOptions(definition, { kind: 'bars', n: 99, f: 'x', names: ['pipeline.mer_db', 'BAD', 'pipeline.mer_db', 'a.b', 'c.d'], other: 1 })).toEqual({
      kind: 'line',
      n: 5,
      f: true,
      names: ['pipeline.mer_db', 'a.b'],
    });
  });

  it('migrates the options of an older version, or returns to the defaults when it cannot', () => {
    expect(migrateInstance(registry, { id: 'a', type: 'probe', version: 1, options: { style: 'area' } })).toMatchObject({ version: 2, options: { kind: 'area', n: 3 } });
    expect(migrateInstance(registry, { id: 'a', type: 'probe', version: 7, options: { kind: 'area' } })).toMatchObject({ version: 2, options: { kind: 'line' } });
    expect(migrateInstance(registry, { id: 'a', type: 'gone', version: 1, options: { q: 1 } })).toEqual({ id: 'a', type: 'gone', version: 1, options: { q: 1 } });
  });
});

describe('edit operations', () => {
  it('moves and resizes on the class that is being edited and stores that grid only', () => {
    const moved = movePlace(base(), 'tablet', context, 'a', 3, 0);
    expect(moved.grids.tablet).not.toBeNull();
    expect(moved.grids.pc).toEqual(base().grids.pc);
    expect(moved.grids.phone).toBeNull();
    valid(moved);
    const resized = resizePlace(base(), 'pc', context, 'a', 9, 6);
    expect(gridOf(resized, 'pc', sizeOf).find((place) => place.id === 'a')).toMatchObject({ w: 9, h: 6 });
    valid(resized);
  });

  it('orders on the phone and keeps one column', () => {
    const ordered = orderPlace(base(), 'phone', context, 'a', 1);
    expect(gridOf(ordered, 'phone', sizeOf).map((place) => place.id)).toEqual(['b', 'a', 'c']);
    expect(gridOf(ordered, 'phone', sizeOf).every((place) => place.w === 1 && place.x === 0)).toBe(true);
  });

  it('hides on one class only, and shows again at the bottom', () => {
    const hidden = hidePlace(base(), 'tablet', context, 'b');
    expect(gridOf(hidden, 'tablet', sizeOf).map((place) => place.id)).toEqual(expect.not.arrayContaining(['b']));
    expect(gridOf(hidden, 'pc', sizeOf).map((place) => place.id)).toContain('b');
    expect(hiddenOn(hidden, 'tablet', sizeOf).map((item) => item.id)).toEqual(['b']);
    const shown = showPlace(hidden, 'tablet', context, 'b');
    expect(gridOf(shown, 'tablet', sizeOf).at(-1)?.id).toBe('b');
    valid(shown);
  });

  it('adds at the bottom of every stored grid and removes everywhere', () => {
    const withTablet = movePlace(base(), 'tablet', context, 'a', 2, 0);
    const added = addInstance(withTablet, instance(nextInstanceId(withTablet), 'probe'), sizeOf);
    expect(nextInstanceId(added)).toBe('u-2');
    for (const deviceClass of ['pc', 'tablet', 'phone'] as const) {
      expect(gridOf(added, deviceClass, sizeOf).map((place) => place.id)).toContain('u-1');
    }
    valid(added);
    const removed = removeInstance(added, 'u-1');
    expect(removed.widgets.map((widget) => widget.id)).toEqual(['a', 'b', 'c']);
    valid(removed);
  });

  it('keeps the widgets that are not drawn out of the way of the ones that are', () => {
    const withHiddenKind = pageOf([instance('a', 'probe'), 0, 0, 6, 4], [instance('s', 'secret'), 6, 0, 6, 4], [instance('c', 'probe'), 0, 4, 6, 3]);
    const ignored = new Set(['s']);
    const moved = movePlace(withHiddenKind, 'pc', { sizeOf, ignored }, 'c', 6, 0);
    valid(moved);
    expect(moved.widgets.map((widget) => widget.id)).toContain('s');
  });
});
