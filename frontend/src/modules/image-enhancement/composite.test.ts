// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { CompositeMode } from '../../api/composite';
import { BLEND, LAYER, NIGHT, ODD, compositeCatalog, compositeResolution } from '../../test/compositeFixtures';
import { ANCHOR, SOURCE_IDS } from '../../test/compositionFixtures';
import { isColourText, keyOfType, modeProblems, modeValid, parseSlot, recipeWithMode, sourcesOfResolution } from './composite';

const { limits } = compositeCatalog();

describe('the recipe with the mode the operator edited', () => {
  it('keeps the renditions, the name and the description, and changes only the mode', () => {
    const mode: CompositeMode = { type: 'blend', opacity: 100 };
    const edited = recipeWithMode(BLEND.recipe, mode);
    expect(edited).toEqual({ ...BLEND.recipe, mode });
    expect(edited.base).toBe(BLEND.recipe.base);
    expect(edited.top).toBe(BLEND.recipe.top);
    expect(BLEND.recipe.mode).toEqual({ type: 'blend', opacity: 5500 });
  });
});

describe('the sources of a resolution', () => {
  it('are the file of each slot, by the label of the slot', () => {
    expect(sourcesOfResolution(compositeResolution(BLEND.recipe))).toEqual({
      'base.red': SOURCE_IDS['2'],
      'base.green': ANCHOR,
      'base.blue': ANCHOR,
      top: SOURCE_IDS['15'],
    });
    expect(sourcesOfResolution(compositeResolution(LAYER.recipe))).toEqual({
      'base.red': SOURCE_IDS['2'],
      'base.green': ANCHOR,
      'base.blue': ANCHOR,
      top: ANCHOR,
    });
  });

  it('are none while a slot has no file, or there is no resolution', () => {
    expect(sourcesOfResolution(null)).toBeNull();
    expect(sourcesOfResolution(compositeResolution(ODD.recipe))).toBeNull();
    const complete = compositeResolution(BLEND.recipe);
    expect(sourcesOfResolution({ ...complete, complete: false })).toBeNull();
    expect(sourcesOfResolution({ ...complete, slots: [] })).toBeNull();
    expect(
      sourcesOfResolution({
        ...complete,
        slots: complete.slots.map((entry, index) => (index === 0 ? { ...entry, product: undefined } : entry)),
      }),
    ).toBeNull();
  });
});

describe('the mode checked in the browser', () => {
  it('accepts the modes of the built-in recipes', () => {
    for (const example of [BLEND, LAYER, NIGHT]) expect(modeValid(example.recipe.mode, limits), example.id).toBe(true);
  });

  it('refuses an opacity outside 0 to the limit, and one that is not a whole number', () => {
    expect(modeProblems({ type: 'blend', opacity: -1 }, limits)).toEqual({
      opacity: 'range',
    });
    expect(modeProblems({ type: 'blend', opacity: 10_001 }, limits)).toEqual({
      opacity: 'range',
    });
    expect(modeProblems({ type: 'blend', opacity: 12.5 }, limits)).toEqual({
      opacity: 'range',
    });
    expect(modeValid({ type: 'blend', opacity: 0 }, limits)).toBe(true);
    expect(modeValid({ type: 'blend', opacity: 10_000 }, limits)).toBe(true);
  });

  it('reads the colour of a key as #rrggbb in either case, and the tolerance as 0 to 255', () => {
    expect(isColourText('#00FF7f')).toBe(true);
    for (const text of ['', '#12', '00ff7f', '#00ff7g', '#00ff7f0']) expect(isColourText(text), text).toBe(false);
    expect(
      modeProblems(
        {
          type: 'layer',
          key: { type: 'colour', colour: 'red', tolerance: 256 },
        },
        limits,
      ),
    ).toEqual({ colour: 'colour', tolerance: 'range' });
    expect(
      modeValid(
        {
          type: 'layer',
          key: { type: 'colour', colour: '#00ff7f', tolerance: 255 },
        },
        limits,
      ),
    ).toBe(true);
    expect(
      modeValid(
        {
          type: 'layer',
          key: { type: 'colour', colour: '#00ff7f', tolerance: 0 },
        },
        limits,
      ),
    ).toBe(true);
    expect(modeValid({ type: 'layer', key: { type: 'alpha' } }, limits)).toBe(true);
  });

  it('keeps the twilight within the elevations of the server and the lower limit below the upper one', () => {
    expect(modeProblems({ type: 'dayNight', twilightLow: -181, twilightHigh: 80 }, limits)).toEqual({ twilightLow: 'range' });
    expect(modeProblems({ type: 'dayNight', twilightLow: 0, twilightHigh: 901 }, limits)).toEqual({ twilightHigh: 'range' });
    expect(modeProblems({ type: 'dayNight', twilightLow: 80, twilightHigh: 80 }, limits)).toEqual({ twilightHigh: 'order' });
    expect(modeProblems({ type: 'dayNight', twilightLow: 90, twilightHigh: 80 }, limits)).toEqual({ twilightHigh: 'order' });
    expect(modeValid({ type: 'dayNight', twilightLow: -180, twilightHigh: 900 }, limits)).toBe(true);
    // The limits are the ones the server sent.
    expect(modeValid({ type: 'dayNight', twilightLow: -180, twilightHigh: 0 }, { ...limits, minElevationTenths: -60 })).toBe(false);
  });

  it('starts a colour key from black with a small tolerance, and keeps the one it has', () => {
    const colour = { type: 'colour', colour: '#ff0000', tolerance: 4 } as const;
    expect(keyOfType('colour', { type: 'alpha' })).toEqual({
      type: 'colour',
      colour: '#000000',
      tolerance: 16,
    });
    expect(keyOfType('colour', colour)).toBe(colour);
    expect(keyOfType('alpha', colour)).toEqual({ type: 'alpha' });
  });
});

describe('the slot labels', () => {
  it('are read apart', () => {
    expect(parseSlot('base.red')).toEqual({ part: 'base', role: 'red' });
    expect(parseSlot('base.blue')).toEqual({ part: 'base', role: 'blue' });
    expect(parseSlot('top')).toEqual({ part: 'top', role: null });
    expect(parseSlot('base')).toEqual({ part: 'base', role: null });
    for (const label of ['', 'middle', 'top.red.green', 'base.cyan', 'Top']) expect(parseSlot(label), label).toBeNull();
  });
});
