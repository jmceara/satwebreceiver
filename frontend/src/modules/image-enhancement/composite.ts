// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The composite mode of the Image Enhancement screen (task 247): pure functions that hold what the operator edits (the
 * built-in recipe chosen and its mode), check the mode in the browser the way the server does, and turn a resolution into
 * the sources a preview and a save ask for. The two renditions of a recipe are never edited here. Nothing here asks the
 * server anything.
 */
import {
  type CompositeLimits,
  type CompositeMode,
  type CompositeRecipe,
  type CompositeResolution,
  type CompositeSources,
  type LayerKey,
} from '../../api/composite';

/** What the operator has chosen: a built-in recipe and the mode it was given, changed. */
export interface CompositeDraft {
  /** The identifier of the built-in recipe, or `null` while none is chosen. */
  readonly example: string | null;
  /** The mode being edited; `null` is the mode of the recipe as the server gave it. */
  readonly mode: CompositeMode | null;
}

export const EMPTY_COMPOSITE_DRAFT: CompositeDraft = {
  example: null,
  mode: null,
};

/** The recipe with the mode the operator edited: `base`, `top`, the name and the description are kept as they are. */
export function recipeWithMode(recipe: CompositeRecipe, mode: CompositeMode): CompositeRecipe {
  return { ...recipe, mode };
}

/**
 * The file of each slot, by the label of the slot, once the scan gives every slot one; `null` while it does not (the preview
 * and the save are not asked for then).
 */
export function sourcesOfResolution(resolution: CompositeResolution | null): CompositeSources | null {
  if (resolution === null || !resolution.complete || resolution.slots.length === 0) return null;
  const sources: Record<string, string> = {};
  for (const entry of resolution.slots) {
    if (entry.status !== 'found' || entry.product === undefined) return null;
    sources[entry.slot] = entry.product.id;
  }
  return sources;
}

// ---- the mode, as the operator reads it ---------------------------------------------------------------------------

/** The scale of the opacity: hundredths of a percent, shown as a percentage. */
export const OPACITY_SCALE = 100;
/** The scale of a sun elevation: tenths of a degree, shown as degrees. */
export const ELEVATION_SCALE = 10;
/** The most the tolerance of a colour key can be. */
export const MAX_TOLERANCE = 255;
/** The colour a key starts from when the operator switches a layer to a colour key. */
export const DEFAULT_KEY_COLOUR = '#000000';
export const DEFAULT_KEY_TOLERANCE = 16;

/** What the browser finds wrong with the value of a control of the mode. */
export type ModeProblem = 'range' | 'colour' | 'order';

export interface LocalModeProblems {
  readonly opacity?: ModeProblem;
  readonly colour?: ModeProblem;
  readonly tolerance?: ModeProblem;
  readonly twilightLow?: ModeProblem;
  readonly twilightHigh?: ModeProblem;
}

const COLOUR = /^#[0-9a-f]{6}$/;

/** Whether `text` is a colour the server reads (`#rrggbb`, in either case). */
export function isColourText(text: string): boolean {
  return COLOUR.test(text.toLowerCase());
}

const inRange = (value: number, min: number, max: number): boolean => Number.isInteger(value) && value >= min && value <= max;

/** The values of `mode` the limits of the server refuse, found without asking it. */
export function modeProblems(mode: CompositeMode, limits: CompositeLimits): LocalModeProblems {
  switch (mode.type) {
    case 'blend':
      return inRange(mode.opacity, 0, limits.maxOpacity) ? {} : { opacity: 'range' };
    case 'layer':
      if (mode.key.type === 'alpha') return {};
      return {
        ...(isColourText(mode.key.colour) ? {} : { colour: 'colour' as const }),
        ...(inRange(mode.key.tolerance, 0, MAX_TOLERANCE) ? {} : { tolerance: 'range' as const }),
      };
    case 'dayNight': {
      const low = inRange(mode.twilightLow, limits.minElevationTenths, limits.maxElevationTenths);
      const high = inRange(mode.twilightHigh, limits.minElevationTenths, limits.maxElevationTenths);
      return {
        ...(low ? {} : { twilightLow: 'range' as const }),
        ...(high ? {} : { twilightHigh: 'range' as const }),
        ...(low && high && mode.twilightLow >= mode.twilightHigh ? { twilightHigh: 'order' as const } : {}),
      };
    }
  }
}

/** Whether every value of `mode` is one the server accepts. */
export function modeValid(mode: CompositeMode, limits: CompositeLimits): boolean {
  return Object.keys(modeProblems(mode, limits)).length === 0;
}

/** The key of a layer as `type`: a colour key starts from black with a small tolerance. */
export function keyOfType(type: LayerKey['type'], current: LayerKey): LayerKey {
  if (type === 'alpha') return { type: 'alpha' };
  return current.type === 'colour'
    ? current
    : {
        type: 'colour',
        colour: DEFAULT_KEY_COLOUR,
        tolerance: DEFAULT_KEY_TOLERANCE,
      };
}

// ---- the slots ----------------------------------------------------------------------------------------------------

export type SlotPart = 'base' | 'top';
export type SlotRole = 'red' | 'green' | 'blue';

/** A slot label read apart: `base.red` is the red role of the base rendition, `top` is the top rendition as one channel. */
export function parseSlot(slot: string): { readonly part: SlotPart; readonly role: SlotRole | null } | null {
  const match = /^(base|top)(?:\.(red|green|blue))?$/.exec(slot);
  if (match === null) return null;
  const part = match[1] === 'top' ? 'top' : 'base';
  const role = match[2];
  return {
    part,
    role: role === 'red' || role === 'green' || role === 'blue' ? role : null,
  };
}
