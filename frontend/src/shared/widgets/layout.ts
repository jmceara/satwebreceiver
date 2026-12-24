// SPDX-License-Identifier: GPL-3.0-or-later

import { DASHBOARD_PRESETS, type DashboardPreset } from '../preferences';
import {
  appendItem,
  compact,
  deriveGrid,
  moveInOrder,
  moveItem,
  normalizeGrid,
  packInOrder,
  removeItem,
  resizeItem,
  samePlaces,
} from './grid';
import { migrateInstance, type WidgetRegistry } from './registry';
import {
  COLUMNS,
  DEVICE_CLASSES,
  MAX_INSTANCES,
  MAX_PAGES,
  type DashboardLayout,
  type DashboardStyleDefinition,
  type DeviceClass,
  type OptionValue,
  type PageGrids,
  type PageLayout,
  type PageSettings,
  type Place,
  type WidgetInstance,
  type WidgetOptions,
  type WidgetSize,
} from './types';

/**
 * Page-level operations of the widget engine: reading a stored layout, the grid of each device class,
 * and the edits of edit mode. All are pure; an edit returns a new page and stores the grid of the
 * device class it was made on (the first edit on a class stores its own grid).
 */

export type SizeOfInstance = (id: string, deviceClass: DeviceClass) => WidgetSize;

/** The context of an edit: sizes by instance, and the instances that are kept but not drawn (mode, permission, unknown type). */
export interface EditContext {
  readonly sizeOf: SizeOfInstance;
  readonly ignored: ReadonlySet<string>;
}

const ID = /^[a-z][a-z0-9-]{0,31}$/;
const TYPE = /^[a-z][a-z0-9-]{0,39}$/;
const OPTION_KEY = /^[a-z][A-Za-z0-9]{0,39}$/;
const RANGES = new Set(['15m', '1h', '6h', '24h', '7d']);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

// ---- reading ----

function sanitizeOptions(value: unknown): WidgetOptions {
  if (!isRecord(value)) return {};
  const result: Record<string, OptionValue> = {};
  for (const [key, raw] of Object.entries(value).slice(0, 16)) {
    if (!OPTION_KEY.test(key)) continue;
    if (raw === null || typeof raw === 'boolean' || (typeof raw === 'number' && Number.isFinite(raw))) result[key] = raw;
    else if (typeof raw === 'string' && raw.length <= 128) result[key] = raw;
    else if (Array.isArray(raw) && raw.length <= 16 && raw.every((item) => typeof item === 'string' && item.length <= 64)) {
      result[key] = raw as string[];
    }
  }
  return result;
}

function sanitizePlaces(value: unknown, deviceClass: DeviceClass, ids: ReadonlySet<string>): Place[] | null | undefined {
  if (value === null) return null;
  if (!Array.isArray(value)) return undefined;
  const places: Place[] = [];
  for (const raw of value.slice(0, MAX_INSTANCES)) {
    if (!isRecord(raw)) continue;
    const { id, x, y, w, h } = raw;
    if (typeof id !== 'string' || !ids.has(id)) continue;
    if (![x, y, w, h].every((n) => typeof n === 'number' && Number.isFinite(n))) continue;
    places.push({ id, x: x as number, y: y as number, w: w as number, h: h as number });
  }
  return normalizeGrid(places, COLUMNS[deviceClass]);
}

/** A stored page reduced to a valid one; `null` when it is not a page. Unknown types are kept. */
export function sanitizePage(value: unknown): PageLayout | null {
  if (!isRecord(value) || !Array.isArray(value['widgets']) || !isRecord(value['grids'])) return null;
  const widgets: WidgetInstance[] = [];
  const seen = new Set<string>();
  for (const raw of value['widgets'].slice(0, MAX_INSTANCES)) {
    if (!isRecord(raw)) continue;
    const { id, type, version } = raw;
    if (typeof id !== 'string' || !ID.test(id) || seen.has(id)) continue;
    if (typeof type !== 'string' || !TYPE.test(type)) continue;
    if (typeof version !== 'number' || !Number.isInteger(version) || version < 1 || version > 999) continue;
    seen.add(id);
    widgets.push({ id, type, version, options: sanitizeOptions(raw['options']) });
  }
  const grids: { -readonly [K in keyof PageGrids]: PageGrids[K] } = {};
  for (const deviceClass of DEVICE_CLASSES) {
    const places = sanitizePlaces(value['grids'][deviceClass], deviceClass, seen);
    if (places !== undefined) grids[deviceClass] = places;
  }
  const result: { settings?: PageSettings; widgets: WidgetInstance[]; grids: PageGrids } = { widgets, grids };
  const settings = value['settings'];
  if (isRecord(settings)) {
    const kept: { -readonly [K in keyof PageSettings]: PageSettings[K] } = {};
    if (typeof settings['range'] === 'string' && RANGES.has(settings['range'])) kept.range = settings['range'] as PageSettings['range'] & string;
    if (typeof settings['compare'] === 'boolean') kept.compare = settings['compare'];
    if (typeof settings['syncZoom'] === 'boolean') kept.syncZoom = settings['syncZoom'];
    result.settings = kept;
  }
  return result;
}

/** The stored layout of one style, reduced to what is valid; `undefined` when there is none. */
export function sanitizeDashboard(value: unknown): DashboardLayout | undefined {
  if (!isRecord(value) || !isRecord(value['pages'])) return undefined;
  const pages: Record<string, PageLayout> = {};
  for (const [name, raw] of Object.entries(value['pages']).slice(0, MAX_PAGES)) {
    if (!TYPE.test(name)) continue;
    const page = sanitizePage(raw);
    if (page !== null) pages[name] = page;
  }
  const preset = DASHBOARD_PRESETS.find((candidate) => candidate === value['preset']);
  return preset === undefined ? { pages } : { preset, pages };
}

const EMPTY_PAGE: PageLayout = { widgets: [], grids: { pc: [] } };

/** The page `pageId` as it is drawn: the stored one, or the default of the preset, with its instances migrated. */
export function resolvePage(
  style: DashboardStyleDefinition,
  registry: WidgetRegistry,
  stored: DashboardLayout | undefined,
  pageId: string,
  stationPreset: DashboardPreset,
): PageLayout {
  const preset = stored?.preset ?? stationPreset;
  const base = style.presets[preset][pageId] ?? style.presets.owner[pageId] ?? EMPTY_PAGE;
  const page = stored?.pages[pageId] ?? base;
  return { ...page, widgets: page.widgets.map((instance) => migrateInstance(registry, instance)) };
}

/** Every page of the style, explicit: the working copy of an edit session. */
export function materialize(
  style: DashboardStyleDefinition,
  registry: WidgetRegistry,
  stored: DashboardLayout | undefined,
  stationPreset: DashboardPreset,
): DashboardLayout {
  const pages: Record<string, PageLayout> = {};
  for (const page of style.pages) pages[page.id] = resolvePage(style, registry, stored, page.id, stationPreset);
  return stored?.preset === undefined || stored.preset === null ? { pages } : { preset: stored.preset, pages };
}

function canonical(page: PageLayout): string {
  const grids = page.grids;
  return JSON.stringify({
    s: page.settings ?? {},
    w: page.widgets.map((widget) => [widget.id, widget.type, widget.version, widget.options ?? {}]),
    g: DEVICE_CLASSES.map((deviceClass) => (grids[deviceClass] ?? null)?.map((p) => [p.id, p.x, p.y, p.w, p.h]) ?? null),
  });
}

/** What is stored for an edited layout: only the pages that differ from the default of the preset (ADR-044, only what was edited). */
export function toStored(
  style: DashboardStyleDefinition,
  registry: WidgetRegistry,
  draft: DashboardLayout,
  stationPreset: DashboardPreset,
): DashboardLayout | undefined {
  const preset = draft.preset ?? stationPreset;
  const pages: Record<string, PageLayout> = {};
  for (const [id, page] of Object.entries(draft.pages)) {
    const base = resolvePage(style, registry, { pages: {} }, id, preset);
    if (canonical(page) !== canonical(base)) pages[id] = page;
  }
  const explicit = draft.preset ?? null;
  if (Object.keys(pages).length === 0 && explicit === null) return undefined;
  return explicit === null ? { pages } : { preset: explicit, pages };
}

export function sameLayout(a: DashboardLayout, b: DashboardLayout): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

// ---- grids ----

/** The grid of a device class: its own when it has one, else derived from the `pc` grid. */
export function gridOf(page: PageLayout, deviceClass: DeviceClass, sizeOf: SizeOfInstance): Place[] {
  const stored = page.grids.pc;
  const pc =
    stored ??
    packInOrder(
      page.widgets.map((widget) => ({ id: widget.id, w: sizeOf(widget.id, 'pc').w, h: sizeOf(widget.id, 'pc').h })),
      COLUMNS.pc,
    );
  if (deviceClass === 'pc') return [...pc];
  const own = page.grids[deviceClass];
  return own === null || own === undefined ? deriveGrid(pc, deviceClass, sizeOf) : [...own];
}

/** What is drawn: the places of the drawn instances, closed up. */
export function displayGrid(places: readonly Place[], ignored: ReadonlySet<string>): Place[] {
  return compact(places.filter((place) => !ignored.has(place.id)));
}

function withGrid(page: PageLayout, deviceClass: DeviceClass, grid: readonly Place[]): PageLayout {
  return { ...page, grids: { ...page.grids, [deviceClass]: grid } };
}

/**
 * Applies `change` to the drawn places of a class and stores the result as the grid of that class.
 * The instances that are kept but not drawn go to the bottom, so the stored grid stays valid.
 */
function editGrid(
  page: PageLayout,
  deviceClass: DeviceClass,
  context: EditContext,
  change: (visible: Place[]) => Place[],
): PageLayout {
  const all = gridOf(page, deviceClass, context.sizeOf);
  const columns = COLUMNS[deviceClass];
  let result = change(all.filter((place) => !context.ignored.has(place.id)));
  for (const kept of all.filter((place) => context.ignored.has(place.id))) result = appendItem(result, kept, columns);
  return withGrid(page, deviceClass, compact(result));
}

export function movePlace(page: PageLayout, deviceClass: DeviceClass, context: EditContext, id: string, x: number, y: number): PageLayout {
  return editGrid(page, deviceClass, context, (places) => moveItem(places, id, x, y, COLUMNS[deviceClass]));
}

export function resizePlace(page: PageLayout, deviceClass: DeviceClass, context: EditContext, id: string, w: number, h: number): PageLayout {
  return editGrid(page, deviceClass, context, (places) =>
    resizeItem(places, id, w, h, COLUMNS[deviceClass], context.sizeOf(id, deviceClass)),
  );
}

export function orderPlace(page: PageLayout, deviceClass: DeviceClass, context: EditContext, id: string, delta: number): PageLayout {
  return editGrid(page, deviceClass, context, (places) => moveInOrder(places, id, delta, COLUMNS[deviceClass]));
}

/** Takes the instance off the grid of this class; it stays in the page and can be shown again. */
export function hidePlace(page: PageLayout, deviceClass: DeviceClass, context: EditContext, id: string): PageLayout {
  return editGrid(page, deviceClass, context, (places) => removeItem(places, id));
}

/** Puts a hidden instance back at the bottom of the grid of this class. */
export function showPlace(page: PageLayout, deviceClass: DeviceClass, context: EditContext, id: string): PageLayout {
  const size = context.sizeOf(id, deviceClass);
  return editGrid(page, deviceClass, context, (places) =>
    places.some((place) => place.id === id) ? places : appendItem(places, { id, w: size.w, h: size.h }, COLUMNS[deviceClass]),
  );
}

/** Deletes the instance and its places on every class. */
export function removeInstance(page: PageLayout, id: string): PageLayout {
  const grids: { -readonly [K in keyof PageGrids]: PageGrids[K] } = {};
  for (const deviceClass of DEVICE_CLASSES) {
    const grid = page.grids[deviceClass];
    if (grid !== undefined) grids[deviceClass] = grid === null ? null : removeItem(grid, id);
  }
  return { ...page, widgets: page.widgets.filter((widget) => widget.id !== id), grids };
}

export function nextInstanceId(page: PageLayout): string {
  let highest = 0;
  for (const widget of page.widgets) {
    const match = /^u-(\d+)$/.exec(widget.id);
    if (match?.[1] !== undefined) highest = Math.max(highest, Number(match[1]));
  }
  return `u-${String(highest + 1)}`;
}

/** Adds an instance at the bottom of every stored grid; the classes that follow the `pc` grid follow it. */
export function addInstance(page: PageLayout, instance: WidgetInstance, sizeOf: SizeOfInstance): PageLayout {
  if (page.widgets.length >= MAX_INSTANCES) return page;
  const grids: { -readonly [K in keyof PageGrids]: PageGrids[K] } = {};
  for (const deviceClass of DEVICE_CLASSES) {
    const grid = page.grids[deviceClass];
    if (grid === undefined) continue;
    const size = sizeOf(instance.id, deviceClass);
    grids[deviceClass] = grid === null ? null : appendItem(grid, { id: instance.id, w: size.w, h: size.h }, COLUMNS[deviceClass]);
  }
  if (grids.pc === undefined || grids.pc === null) {
    const size = sizeOf(instance.id, 'pc');
    grids.pc = appendItem(page.grids.pc ?? [], { id: instance.id, w: size.w, h: size.h }, COLUMNS.pc);
  }
  return { ...page, widgets: [...page.widgets, instance], grids };
}

export function setOptions(page: PageLayout, id: string, options: WidgetOptions): PageLayout {
  return { ...page, widgets: page.widgets.map((widget) => (widget.id === id ? { ...widget, options } : widget)) };
}

/** The grid of a smaller class follows the `pc` grid again. */
export function followPc(page: PageLayout, deviceClass: 'tablet' | 'phone'): PageLayout {
  return { ...page, grids: { ...page.grids, [deviceClass]: null } };
}

export function hasOwnGrid(page: PageLayout, deviceClass: DeviceClass): boolean {
  return deviceClass !== 'pc' && page.grids[deviceClass] !== null && page.grids[deviceClass] !== undefined;
}

/** The instances that have no place on this class: hidden there. */
export function hiddenOn(page: PageLayout, deviceClass: DeviceClass, sizeOf: SizeOfInstance): WidgetInstance[] {
  const placed = new Set(gridOf(page, deviceClass, sizeOf).map((place) => place.id));
  return page.widgets.filter((widget) => !placed.has(widget.id));
}

export function placeOf(page: PageLayout, deviceClass: DeviceClass, sizeOf: SizeOfInstance, id: string): Place | undefined {
  return gridOf(page, deviceClass, sizeOf).find((place) => place.id === id);
}

export { samePlaces };
