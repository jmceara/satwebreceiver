// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { ConfigDocument } from '../api/types';
import { imagesWith, shownTypes } from './pictureTypes';

const ids = (images: Record<string, unknown>) => shownTypes({ settings: { images } } as unknown as ConfigDocument).map((type) => type.id);

describe('the types of picture', () => {
  it('shows the three of a new station, and never none', () => {
    expect(ids({})).toEqual(['colour', 'clouds', 'moisture']);
    expect(ids({ simpleTypeColour: false, simpleTypeClouds: false, simpleTypeMoisture: false })).toEqual(['colour']);
    expect(ids({ simpleTypeColour: false, simpleTypeStorms: true })).toEqual(['clouds', 'moisture', 'storms']);
  });

  it('turns on the rules of a shown type and leaves the others as they are', () => {
    const images = { enhancementRules: { 'l2-sst': { enabled: false }, 'ch13-enhanced': { enabled: true } } };
    const next = imagesWith(images, new Set(['seaTemperature']));
    expect(next['enhancementRules']).toEqual({ 'l2-sst': { enabled: true }, 'ch13-enhanced': { enabled: true } });
    expect(next).toMatchObject({ simpleTypeSeaTemperature: true, simpleTypeClouds: false });
  });
});
