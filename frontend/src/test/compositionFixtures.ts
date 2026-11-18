// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Synthetic answers of the RGB composition resources (task 104), of the shapes of `crates/swr-api/src/compose.rs`. The
 * channels and times are invented; nothing here is data a station received.
 */
import type {
  CompositionCatalog,
  ExampleRecipe,
  Recipe,
  Resolution,
  ResolvedRole,
  Role,
  SavedComposition,
  SavedRecipe,
  ScanProduct,
  ScanSibling,
  ScanSiblings,
} from '../api/composition';
import type { EnhancementVersion } from '../api/enhancement';

export const ANCHOR = 'ab'.repeat(16);
export const SOURCE_IDS: Readonly<{ '2': string; '7': string; '9': string; '13': string; '15': string }> = {
  '2': 'c2'.repeat(16),
  '7': 'c7'.repeat(16),
  '9': 'c9'.repeat(16),
  '13': ANCHOR,
  '15': 'cf'.repeat(16),
};
export const COMPOSITION_ID = 'dd'.repeat(16);

export function scanProduct(channel: string, changes: Partial<ScanProduct> = {}): ScanProduct {
  return {
    id: (SOURCE_IDS as Readonly<Record<string, string>>)[channel] ?? 'ee'.repeat(16),
    satellite: 'goes-19',
    region: 'Full Disk',
    channel,
    status: 'complete',
    time: '2026-11-14T12:00:00.000Z',
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 10,
    sizeBytes: 29_000_000,
    ...changes,
  };
}

export function sibling(channel: string, changes: Partial<ScanSibling> = {}): ScanSibling {
  return { ...scanProduct(channel), offsetMs: 2_000, usable: true, reason: null, anchor: channel === '13', ...changes };
}

/** The scan of the anchor: channels 2, 7, 13 (the anchor) and 15 are usable, 9 was received incomplete. */
export function siblings(): ScanSiblings {
  return {
    anchor: scanProduct('13'),
    toleranceSeconds: 60,
    items: [
      sibling('2', { offsetMs: -1_000 }),
      sibling('7'),
      sibling('9', {
        status: 'incomplete',
        usable: false,
        reason: { code: 'source_incomplete', message: 'The red source was received incomplete.' },
      }),
      sibling('13', { offsetMs: 0 }),
      sibling('15', { offsetMs: 4_000 }),
    ],
  };
}

const gamma = (value: number) => [{ id: 'gamma', parameters: { gamma: value } }];

export function recipe(changes: Partial<Recipe> = {}): Recipe {
  return {
    schema: 1,
    name: 'Infrared 7 / 13 / 15, plain',
    description: 'Example: three infrared windows as red, green and blue.',
    roles: {
      red: { channel: '7', chain: [{ id: 'invert' }] },
      green: { channel: '13' },
      blue: { channel: '15' },
    },
    finish: gamma(120),
    ...changes,
  };
}

export const EXAMPLE: ExampleRecipe = {
  id: 'ir-plain-7-13-15',
  title: 'Infrared 7 / 13 / 15, plain',
  note: 'Example, not a calibrated product. Channels 7, 13 and 15 as red, green and blue.',
  example: true,
  requires: ['7', '13', '15'],
  recipe: recipe(),
};

export const EXAMPLE_VISIBLE: ExampleRecipe = {
  id: 'visible-infrared-2-13',
  title: 'Visible and infrared, convection style',
  note: 'Example, not a calibrated product. The visible channel 2 as red and green and channel 13 as blue.',
  example: true,
  requires: ['2', '13'],
  recipe: recipe({
    name: 'Visible and infrared, convection style',
    roles: {
      red: { channel: '2', chain: gamma(170) },
      green: { channel: '2', chain: gamma(170) },
      blue: { channel: '13' },
    },
    finish: [],
  }),
};

export function savedRecipe(changes: Partial<SavedRecipe> = {}): SavedRecipe {
  return {
    id: 'my-clouds',
    name: 'My clouds',
    description: null,
    example: false,
    createdAt: '2026-11-17T09:00:00.000Z',
    updatedAt: '2026-11-17T09:30:00.000Z',
    recipe: recipe({ name: 'My clouds', description: undefined, roles: { red: { channel: '2' }, green: { channel: '7' }, blue: { channel: '13' } }, finish: [] }),
    ...changes,
  };
}

export function catalog(changes: Partial<CompositionCatalog> = {}): CompositionCatalog {
  return {
    roles: ['red', 'green', 'blue'],
    schema: 1,
    toleranceSeconds: 60,
    examples: [EXAMPLE, EXAMPLE_VISIBLE],
    recipes: [savedRecipe()],
    limits: {
      maxRecipes: 32,
      maxRecipeBytes: 16_384,
      maxIdChars: 48,
      maxNameChars: 60,
      maxDescriptionChars: 200,
      maxChannelChars: 16,
      maxSteps: 16,
      minPreviewSide: 64,
      maxPreviewSide: 2048,
      maxVersions: 100,
    },
    ...changes,
  };
}

/** What the scan gives each role of `recipe` (the channels of `siblings()`), the way the server answers. */
export function resolution(subject: Recipe): Resolution {
  const items = siblings().items;
  const roles: ResolvedRole[] = (['red', 'green', 'blue'] as const).map((role: Role): ResolvedRole => {
    const channel = subject.roles[role].channel;
    const found = items.find((item) => item.channel === channel);
    if (found === undefined) {
      return {
        role,
        channel,
        status: 'missing',
        reason: { code: 'source_missing', message: `No complete original of channel ${channel} was received in this scan.` },
      };
    }
    if (!found.usable) return { role, channel, status: 'refused', reason: found.reason ?? { code: 'source_incomplete', message: 'm' } };
    return { role, channel, status: 'found', product: { ...scanProduct(channel), offsetMs: found.offsetMs } };
  });
  return {
    anchor: scanProduct('13'),
    toleranceSeconds: 60,
    recipe: subject,
    roles,
    complete: roles.every((entry) => entry.status === 'found'),
  };
}

export function compositionVersion(changes: Partial<EnhancementVersion> = {}): EnhancementVersion {
  return {
    id: COMPOSITION_ID,
    kind: 'enhanced',
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 8,
    channels: 3,
    sizeBytes: 31_000_000,
    createdAt: '2026-11-18T10:00:00.000Z',
    fileName: 'goes-19_enhanced_20261114T120000Z_derived-enhanced.png',
    checksum: 'a'.repeat(64),
    checksumAlgorithm: 'sha256',
    chain: null,
    digest: 'abcd1234',
    available: true,
    derivation: 'composition',
    parents: [
      { role: 'red', id: SOURCE_IDS['7'], channel: '7', checksum: '1'.repeat(64), available: true },
      { role: 'green', id: SOURCE_IDS['13'], channel: '13', checksum: '2'.repeat(64), available: true },
      { role: 'blue', id: SOURCE_IDS['15'], channel: '15', checksum: '3'.repeat(64), available: true },
    ],
    recipe: { ...recipe() },
    recipeDigest: 'beef0123',
    ...changes,
  };
}

export function savedComposition(created = true, changes: Partial<EnhancementVersion> = {}): SavedComposition {
  return { kind: 'composition', created, gridWidthPx: 5424, gridHeightPx: 5424, version: compositionVersion(changes) };
}
