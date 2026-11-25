// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The map layers of the viewer (task 246): which layers are on and the graticule spacing, kept in the address of the viewer
 * (`layers=borders,states,grid&gridStep=15`, defaults left out) so a reload, the back button and a link restore them, and what
 * of an answer of the server is shown for them. Pure: no element, no React.
 */
import { canonicalLayers, DEFAULT_GRID_STEP, GRID_STEPS, MAP_LAYERS, type MapLayer, type MapLayerId, type MapOverlay } from '../../api/overlay';
import type { TranslationKey } from '../../i18n/catalog';

export const LAYERS_PARAM = 'layers';
export const GRID_STEP_PARAM = 'gridStep';

/** What the person chose: the layers that are on and the spacing of the graticule, in degrees. */
export interface MapSelection {
  readonly layers: readonly MapLayerId[];
  readonly gridStep: number;
}

export const NO_LAYERS: MapSelection = { layers: [], gridStep: DEFAULT_GRID_STEP };

function isLayerId(value: string): value is MapLayerId {
  return (MAP_LAYERS as readonly string[]).includes(value);
}

/**
 * The selection written in an address. An unknown layer or a spacing the interface does not offer is ignored, as a link
 * typed by hand or left by an older version may carry them.
 */
export function readSelection(layers: string | null, gridStep: string | null): MapSelection {
  const asked = (layers ?? '').split(',').filter(isLayerId);
  const step = /^\d{1,2}$/.test(gridStep ?? '') ? Number(gridStep) : DEFAULT_GRID_STEP;
  return {
    layers: canonicalLayers(asked),
    gridStep: (GRID_STEPS as readonly number[]).includes(step) ? step : DEFAULT_GRID_STEP,
  };
}

/** The query parameters with the selection written in them; a default (no layer, a 10° graticule) is left out. */
export function writeSelection(params: URLSearchParams, selection: MapSelection): URLSearchParams {
  const next = new URLSearchParams(params);
  const layers = canonicalLayers(selection.layers);
  if (layers.length === 0) next.delete(LAYERS_PARAM);
  else next.set(LAYERS_PARAM, layers.join(','));
  if (selection.gridStep === DEFAULT_GRID_STEP) next.delete(GRID_STEP_PARAM);
  else next.set(GRID_STEP_PARAM, String(selection.gridStep));
  return next;
}

/** The selection with `layer` turned on or off. */
export function toggleLayer(selection: MapSelection, layer: MapLayerId, on: boolean): MapSelection {
  const rest = selection.layers.filter((id) => id !== layer);
  return { ...selection, layers: canonicalLayers(on ? [...rest, layer] : rest) };
}

/**
 * The key an answer is cached under: the set of layers and, only when the graticule is in it, the spacing (the other layers
 * do not depend on it). `null` when no layer is on: nothing is asked.
 */
export function selectionKey(selection: MapSelection): string | null {
  const layers = canonicalLayers(selection.layers);
  if (layers.length === 0) return null;
  return `${layers.join(',')}|${String(layers.includes('grid') ? selection.gridStep : DEFAULT_GRID_STEP)}`;
}

/**
 * The layers of an answer that are on now. An answer for an older selection (kept on screen while a new one is asked)
 * never shows a layer that was turned off, nor a graticule of another spacing.
 */
export function shownLayers(overlay: MapOverlay | null, selection: MapSelection): readonly MapLayer[] {
  if (overlay === null || !overlay.georeferenced) return [];
  return overlay.layers.filter(
    (layer) => selection.layers.includes(layer.id) && (layer.id !== 'grid' || overlay.gridStepDegrees === selection.gridStep),
  );
}

/** The reasons the server gives that the interface has a translation for; any other is shown as the server wrote it. */
const KNOWN_REASONS: Readonly<Record<string, TranslationKey>> = {
  // What a derived version cannot inherit from its sources (task 292, `crates/swr-image/src/inherited.rs`).
  'the version has no recorded recipe': 'viewer.inherited.reason.noRecipe',
  'a step of the version moved its pixels (crop, rotation or flip)': 'viewer.inherited.reason.moved',
  'the sources of the version are no longer stored': 'viewer.inherited.reason.sourcesGone',
  'the size of the version does not match its sources': 'viewer.inherited.reason.sizeMismatch',
  'no source of the version is georeferenced': 'viewer.inherited.reason.noNavigation',
  'no source of the version has a physical value': 'viewer.inherited.reason.noValues',
  'the image has no navigation record': 'viewer.map.reason.noRecord',
  'the image has no record': 'viewer.map.reason.noRecord',
  'the projection is not the normalized geostationary projection': 'viewer.map.reason.projection',
  'the navigation record is incomplete': 'viewer.map.reason.incomplete',
  'the navigation record has a zero scaling factor': 'viewer.map.reason.incomplete',
  'the image size is not known': 'viewer.map.reason.size',
  'the sweep angle axis is not known': 'viewer.map.reason.incomplete',
  'the ellipsoid or the satellite height is out of range': 'viewer.map.reason.incomplete',
};

/** The key of the translated reason, or `null` for a sentence this interface does not know. */
export function reasonKey(reason: string): TranslationKey | null {
  return KNOWN_REASONS[reason] ?? null;
}
