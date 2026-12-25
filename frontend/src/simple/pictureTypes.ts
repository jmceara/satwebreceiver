// SPDX-License-Identifier: GPL-3.0-or-later

import type { ConfigDocument } from '../api/types';
import { sectionOf } from './settings/stationDocument';

/**
 * The types of picture of the Simple mode (task 452), in the order of the approved drawing. `rules` are the automatic
 * enhanced products that make a type, of GOES and of Himawari; `gigabytesPerDay` is the size measured on a station.
 */
export const PICTURE_TYPES = [
  { id: 'colour', option: 'simpleTypeColour', rules: ['usrg-geocolor', 'usrg-geocolor-himawari9'], byDefault: true, gigabytesPerDay: 1.2 },
  { id: 'clouds', option: 'simpleTypeClouds', rules: ['ch13-enhanced'], byDefault: true, gigabytesPerDay: 0.7 },
  { id: 'moisture', option: 'simpleTypeMoisture', rules: ['ch09-enhanced'], byDefault: true, gigabytesPerDay: 0.5 },
  { id: 'storms', option: 'simpleTypeStorms', rules: ['usrg-geofusion', 'usrg-geofusion-himawari9'], byDefault: false, gigabytesPerDay: 1.2 },
  { id: 'seaTemperature', option: 'simpleTypeSeaTemperature', rules: ['l2-sst'], byDefault: false, gigabytesPerDay: 0.1 },
  { id: 'groundTemperature', option: 'simpleTypeGroundTemperature', rules: ['l2-lst'], byDefault: false, gigabytesPerDay: 0.1 },
  { id: 'cloudHeight', option: 'simpleTypeCloudHeight', rules: ['l2-acha'], byDefault: false, gigabytesPerDay: 0.1 },
] as const;

export type PictureType = (typeof PICTURE_TYPES)[number];
export type PictureTypeId = PictureType['id'];

/** The types the station shows; the colour picture when its document turns every one off. */
export function shownTypes(document: ConfigDocument | null): readonly PictureType[] {
  const images = document === null ? {} : sectionOf(document, 'images');
  const shown = PICTURE_TYPES.filter((type) => {
    const value = images[type.option];
    return typeof value === 'boolean' ? value : type.byDefault;
  });
  return shown.length > 0 ? shown : [PICTURE_TYPES[0]];
}

/** The `images` section with `chosen` shown. A type turned on has its rules on too; one turned off keeps them. */
export function imagesWith(images: Record<string, unknown>, chosen: ReadonlySet<PictureTypeId>): Record<string, unknown> {
  const rules = { ...(images['enhancementRules'] as Record<string, Record<string, unknown>> | undefined) };
  for (const type of PICTURE_TYPES) {
    if (!chosen.has(type.id)) continue;
    for (const id of type.rules) {
      const rule = rules[id];
      if (rule !== undefined) rules[id] = { ...rule, enabled: true };
    }
  }
  return {
    ...images,
    // Without the master switch no rule runs and the type would never appear.
    enhancedProducts: true,
    ...Object.fromEntries(PICTURE_TYPES.map((type) => [type.option, chosen.has(type.id)])),
    ...(images['enhancementRules'] === undefined ? {} : { enhancementRules: rules }),
  };
}
