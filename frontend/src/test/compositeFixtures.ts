// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Synthetic answers of the composite resources (task 247), of the shapes of `crates/swr-api/src/composite.rs`. The channels
 * and times are invented (those of `compositionFixtures`); nothing here is data a station received.
 */
import type {
  CompositeCatalog,
  CompositeExample,
  CompositeMode,
  CompositeRecipe,
  CompositeResolution,
  ResolvedSlot,
  SavedComposite,
} from '../api/composite';
import type { EnhancementVersion } from '../api/enhancement';
import { SOURCE_IDS, compositionVersion, siblings } from './compositionFixtures';

export const COMPOSITE_ID = 'ee'.repeat(16);

const falseColour = (red: string, green: string, blue: string) => ({
  composition: {
    schema: 1,
    name: 'False colour',
    roles: {
      red: { channel: red },
      green: { channel: green },
      blue: { channel: blue },
    },
    merge: { kind: 'lookup2d', table: 'wx-star' },
  },
});

const gradient = (channel: string, table: string) => ({
  channel,
  chain: [{ id: 'colormap', version: 1, parameters: { table } }],
});

export function compositeRecipe(
  name: string,
  mode: CompositeMode,
  top = gradient('15', 'goestools-ir'),
  base: Record<string, unknown> = falseColour('2', '13', '13'),
): CompositeRecipe {
  return { schema: 1, name, description: `${name}.`, base, top, mode };
}

const NOTE = 'Visual enhancement, not a calibrated product.';

export const BLEND: CompositeExample = {
  id: 'fc-ir-cold-tops-blend',
  title: 'False colour + IR cold tops (blend)',
  note: `${NOTE} The false colour with the enhanced infrared of channel 15 laid over it at 55 %.`,
  example: true,
  requires: ['2', '13', '15'],
  credit: 'wx-star table by the Goestools authors; gradients by SatDump.',
  recipe: compositeRecipe('False colour + IR cold tops (blend)', {
    type: 'blend',
    opacity: 5500,
  }),
};

export const LAYER: CompositeExample = {
  id: 'fc-ir-cold-tops-layer',
  title: 'False colour + IR cold tops (layer)',
  note: `${NOTE} Only the coloured cold cloud tops of channel 13 lie over the false colour.`,
  example: true,
  requires: ['2', '13'],
  credit: 'wx-star table by the Goestools authors.',
  recipe: compositeRecipe('False colour + IR cold tops (layer)', { type: 'layer', key: { type: 'alpha' } }, gradient('13', 'satdump-ir-transparent')),
};

export const NIGHT: CompositeExample = {
  id: 'fc-day-ir-night',
  title: 'False colour day / IR night',
  note: `${NOTE} The false colour where the sun is up and the infrared of channel 13 where it is down.`,
  example: true,
  requires: ['2', '13'],
  credit: null,
  recipe: compositeRecipe('False colour day / IR night', { type: 'dayNight', twilightLow: 0, twilightHigh: 80 }, gradient('13', 'satdump-ir')),
};

/** A recipe that needs channel 8, which the scan did not receive, and channel 9, which was received incomplete. */
export const ODD: CompositeExample = {
  id: 'odd-8-9',
  title: 'Odd channels',
  note: `${NOTE} Channels 7, 8 and 9.`,
  example: true,
  requires: ['7', '8', '9'],
  recipe: compositeRecipe('Odd channels', { type: 'blend', opacity: 5000 }, gradient('9', 'goestools-ir'), {
    channel: '8',
    chain: [{ id: 'colormap', version: 1, parameters: { table: 'satdump-ir' } }],
  }),
};

export function compositeCatalog(changes: Partial<CompositeCatalog> = {}): CompositeCatalog {
  return {
    schema: 1,
    toleranceSeconds: 60,
    modes: ['blend', 'layer', 'dayNight'],
    examples: [BLEND, LAYER, NIGHT],
    limits: {
      maxNameChars: 60,
      maxDescriptionChars: 200,
      maxOpacity: 10_000,
      minElevationTenths: -180,
      maxElevationTenths: 900,
      sunStepPx: 16,
      minPreviewSide: 64,
      maxPreviewSide: 2048,
      maxVersions: 100,
    },
    ...changes,
  };
}

/** The slots of a recipe, base first, as the server labels them. */
export function slotsOf(recipe: CompositeRecipe): {
  slot: string;
  part: 'base' | 'top';
  role?: 'red' | 'green' | 'blue';
  channel: string;
}[] {
  const out: {
    slot: string;
    part: 'base' | 'top';
    role?: 'red' | 'green' | 'blue';
    channel: string;
  }[] = [];
  for (const part of ['base', 'top'] as const) {
    const rendition = recipe[part] as {
      channel?: string;
      composition?: {
        roles: Record<'red' | 'green' | 'blue', { channel: string }>;
      };
    };
    if (rendition.composition !== undefined) {
      for (const role of ['red', 'green', 'blue'] as const) {
        out.push({
          slot: `${part}.${role}`,
          part,
          role,
          channel: rendition.composition.roles[role].channel,
        });
      }
    } else {
      out.push({ slot: part, part, channel: rendition.channel ?? '' });
    }
  }
  return out;
}

/** What the scan (the channels of `siblings()`) gives each slot of `recipe`, the way the server answers. */
export function compositeResolution(recipe: CompositeRecipe): CompositeResolution {
  const items = siblings().items;
  const slots: ResolvedSlot[] = slotsOf(recipe).map((slot): ResolvedSlot => {
    const found = items.find((item) => item.channel === slot.channel);
    const base = {
      slot: slot.slot,
      part: slot.part,
      ...(slot.role === undefined ? {} : { role: slot.role }),
      channel: slot.channel,
    };
    if (found === undefined) {
      return {
        ...base,
        status: 'missing',
        reason: {
          code: 'source_missing',
          message: `No complete original of channel ${slot.channel} was received in this scan.`,
        },
      };
    }
    if (!found.usable) {
      return {
        ...base,
        status: 'refused',
        reason: found.reason ?? { code: 'source_incomplete', message: 'm' },
      };
    }
    return {
      ...base,
      status: 'found',
      product: {
        id: found.id,
        satellite: found.satellite,
        region: found.region,
        channel: found.channel,
        status: found.status,
        time: found.time,
        widthPx: found.widthPx,
        heightPx: found.heightPx,
        offsetMs: found.offsetMs,
      },
    };
  });
  return {
    anchor: SOURCE_IDS['13'],
    toleranceSeconds: 60,
    recipe,
    slots,
    complete: slots.every((entry) => entry.status === 'found'),
  };
}

export function compositeVersion(changes: Partial<EnhancementVersion> = {}): EnhancementVersion {
  return compositionVersion({
    id: COMPOSITE_ID,
    fileName: 'goes-19_enhanced_20261114T120000Z_derived-composite.png',
    derivation: 'composite',
    parents: [
      {
        slot: 'base.red',
        id: SOURCE_IDS['2'],
        channel: '2',
        checksum: '1'.repeat(64),
        available: true,
      },
      {
        slot: 'base.green',
        id: SOURCE_IDS['13'],
        channel: '13',
        checksum: '2'.repeat(64),
        available: true,
      },
      {
        slot: 'base.blue',
        id: SOURCE_IDS['13'],
        channel: '13',
        checksum: '2'.repeat(64),
        available: true,
      },
      {
        slot: 'top',
        id: SOURCE_IDS['15'],
        channel: '15',
        checksum: '3'.repeat(64),
        available: true,
      },
    ],
    recipe: { ...BLEND.recipe },
    recipeDigest: 'cafe0123',
    ...changes,
  });
}

export function savedComposite(created = true, changes: Partial<EnhancementVersion> = {}): SavedComposite {
  return { kind: 'composite', created, version: compositeVersion(changes) };
}
