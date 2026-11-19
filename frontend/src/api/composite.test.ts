// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import {
  NO_COMPOSITE_PROBLEMS,
  getComposites,
  isCompositeCatalog,
  isCompositeMode,
  isCompositeRecipe,
  isCompositeResolution,
  isSavedComposite,
  modeHasProblems,
  previewComposite,
  resolveComposite,
  saveComposite,
  sortCompositeProblems,
} from './composite';
import { isComposite, isComposition, isEnhancementList, isSavedEnhancement } from './enhancement';
import { isProductDetail } from './guards';
import { ANCHOR, SOURCE_IDS, compositionVersion } from '../test/compositionFixtures';
import {
  BLEND,
  LAYER,
  NIGHT,
  compositeCatalog,
  compositeRecipe,
  compositeResolution,
  compositeVersion,
  savedComposite,
} from '../test/compositeFixtures';

const COMPOSITE_PRODUCT = 'dd'.repeat(16);
const sources = {
  'base.red': SOURCE_IDS['2'],
  'base.green': SOURCE_IDS['13'],
  'base.blue': SOURCE_IDS['13'],
  top: SOURCE_IDS['15'],
};

describe('the guards of the composite resources', () => {
  it('accept the catalog, the resolution and the answer of a save', () => {
    expect(isCompositeCatalog(compositeCatalog())).toBe(true);
    expect(isCompositeResolution(compositeResolution(BLEND.recipe))).toBe(true);
    expect(isSavedComposite(savedComposite())).toBe(true);
    expect(isCompositeRecipe(NIGHT.recipe)).toBe(true);
  });

  it('read every mode of a recipe and refuse a mode that is malformed', () => {
    expect(isCompositeMode({ type: 'blend', opacity: 5500 })).toBe(true);
    expect(isCompositeMode({ type: 'layer', key: { type: 'alpha' } })).toBe(true);
    expect(
      isCompositeMode({
        type: 'layer',
        key: { type: 'colour', colour: '#00ff7f', tolerance: 12 },
      }),
    ).toBe(true);
    expect(isCompositeMode({ type: 'dayNight', twilightLow: 0, twilightHigh: 80 })).toBe(true);
    for (const mode of [
      null,
      'blend',
      { type: 'blend' },
      { type: 'blend', opacity: '55' },
      { type: 'blend', opacity: 55.5 },
      { type: 'layer' },
      { type: 'layer', key: { type: 'colour', colour: 'red', tolerance: 1 } },
      { type: 'layer', key: { type: 'colour', colour: '#00ff7f' } },
      { type: 'layer', key: { type: 'hue' } },
      { type: 'dayNight', twilightLow: 0 },
      { type: 'dayNight', twilightLow: 0, twilightHigh: '80' },
      { type: 'mosaic', opacity: 1 },
    ]) {
      expect(isCompositeMode(mode), JSON.stringify(mode)).toBe(false);
    }
  });

  it('tolerate members it does not know, and refuse a recipe that is not schema 1 or lacks a rendition', () => {
    expect(isCompositeRecipe({ ...BLEND.recipe, future: true })).toBe(true);
    expect(isCompositeRecipe({ ...BLEND.recipe, description: undefined })).toBe(true);
    expect(isCompositeRecipe({ ...BLEND.recipe, schema: 2 })).toBe(false);
    expect(isCompositeRecipe({ ...BLEND.recipe, name: 4 })).toBe(false);
    expect(isCompositeRecipe({ ...BLEND.recipe, base: 'x' })).toBe(false);
    expect(isCompositeRecipe({ ...BLEND.recipe, top: {} })).toBe(false);
    expect(isCompositeRecipe({ ...BLEND.recipe, mode: { type: 'blend' } })).toBe(false);
    expect(isCompositeRecipe(null)).toBe(false);
  });

  it('refuse a catalog with a malformed example, mode list or limit', () => {
    expect(
      isCompositeCatalog({
        ...compositeCatalog(),
        examples: [{ ...BLEND, example: false }],
      }),
    ).toBe(false);
    expect(
      isCompositeCatalog({
        ...compositeCatalog(),
        examples: [{ ...BLEND, requires: [2] }],
      }),
    ).toBe(false);
    expect(
      isCompositeCatalog({
        ...compositeCatalog(),
        examples: [{ ...BLEND, credit: 4 }],
      }),
    ).toBe(false);
    expect(isCompositeCatalog({ ...compositeCatalog(), modes: ['blend', 'mosaic'] })).toBe(false);
    expect(
      isCompositeCatalog({
        ...compositeCatalog(),
        limits: { ...compositeCatalog().limits, maxOpacity: '10000' },
      }),
    ).toBe(false);
    expect(isCompositeCatalog({ ...compositeCatalog(), toleranceSeconds: 'x' })).toBe(false);
    // The credit of an example is optional or null.
    expect(
      isCompositeCatalog({
        ...compositeCatalog(),
        examples: [
          { ...BLEND, credit: undefined },
          { ...BLEND, credit: null },
        ],
      }),
    ).toBe(true);
    // A lower elevation limit is negative.
    expect(
      isCompositeCatalog({
        ...compositeCatalog(),
        limits: { ...compositeCatalog().limits, minElevationTenths: -180 },
      }),
    ).toBe(true);
  });

  it('refuse a resolution whose slots do not agree with their status', () => {
    const good = compositeResolution(BLEND.recipe);
    const first = good.slots[0];
    if (first === undefined) throw new Error('no slot');
    const missing = {
      ...first,
      status: 'missing',
      product: undefined,
      reason: { code: 'source_missing', message: 'm' },
    };
    expect(isCompositeResolution({ ...good, slots: [missing] })).toBe(true);
    expect(
      isCompositeResolution({
        ...good,
        slots: [{ ...missing, reason: undefined }],
      }),
    ).toBe(false);
    expect(
      isCompositeResolution({
        ...good,
        slots: [{ ...first, product: undefined }],
      }),
    ).toBe(false);
    expect(
      isCompositeResolution({
        ...good,
        slots: [{ ...first, reason: { code: 'x', message: 'm' } }],
      }),
    ).toBe(false);
    expect(isCompositeResolution({ ...good, slots: [{ ...first, status: 'lost' }] })).toBe(false);
    expect(isCompositeResolution({ ...good, slots: [{ ...first, part: 'middle' }] })).toBe(false);
    expect(isCompositeResolution({ ...good, slots: [{ ...first, role: 'cyan' }] })).toBe(false);
    expect(isCompositeResolution({ ...good, slots: [{ ...first, slot: '' }] })).toBe(false);
    expect(isCompositeResolution({ ...good, complete: 'yes' })).toBe(false);
    // The role is absent for one channel.
    const top = good.slots.find((entry) => entry.slot === 'top');
    expect(top?.role).toBeUndefined();
    expect(isCompositeResolution({ ...good, slots: top === undefined ? [] : [top] })).toBe(true);
  });

  it('refuse a saved composite that is not one: another kind, a composition or a chain version', () => {
    expect(isSavedComposite({ ...savedComposite(), kind: 'composition' })).toBe(false);
    expect(isSavedComposite({ ...savedComposite(), created: 'yes' })).toBe(false);
    expect(isSavedComposite({ ...savedComposite(), version: compositionVersion() })).toBe(false);
    expect(
      isSavedComposite({
        ...savedComposite(),
        version: compositeVersion({ derivation: 'chain' }),
      }),
    ).toBe(false);
    expect(isSavedComposite(null)).toBe(false);
  });
});

describe('the parents of a stored composite', () => {
  it('are read by slot, and an RGB composition is still read by role', () => {
    const list = {
      items: [compositeVersion(), compositionVersion()],
      maxVersions: 100,
    };
    expect(isEnhancementList(list)).toBe(true);
    expect(isSavedEnhancement({ created: false, version: compositeVersion() })).toBe(true);
    expect(isComposite(compositeVersion())).toBe(true);
    expect(isComposition(compositeVersion())).toBe(false);
    expect(isComposite(compositionVersion())).toBe(false);
  });

  it('are refused when a composite names them by role, a composition by slot, or a parent has neither', () => {
    const roleParent = { role: 'red' as const, id: SOURCE_IDS['2'], available: true };
    const slotParent = { slot: 'top', id: SOURCE_IDS['15'], available: true };
    for (const version of [
      compositeVersion({
        parents: [{ role: 'red', id: SOURCE_IDS['2'], available: true }],
      }),
      compositionVersion({ parents: [slotParent] }),
      compositeVersion({ parents: [{ id: SOURCE_IDS['2'], available: true }] }),
      compositeVersion({
        parents: [{ slot: '', id: SOURCE_IDS['2'], available: true }],
      }),
      compositeVersion({
        parents: [
          {
            slot: 4 as unknown as string,
            id: SOURCE_IDS['2'],
            available: true,
          },
        ],
      }),
      compositeVersion({ parents: undefined }),
    ]) {
      expect(isEnhancementList({ items: [version], maxVersions: 100 }), JSON.stringify(version.parents)).toBe(false);
    }
    expect(
      isEnhancementList({
        items: [compositionVersion({ parents: [roleParent] })],
        maxVersions: 100,
      }),
    ).toBe(true);
  });

  it('are read in the detail of a product by slot too', () => {
    const detail = {
      id: COMPOSITE_PRODUCT,
      satellite: 'goes-19',
      channel: null,
      region: 'Full Disk',
      productType: 'enhanced',
      format: 'png',
      status: 'complete',
      media: 'image',
      time: '2026-11-14T12:00:00.000Z',
      timeFromReception: false,
      widthPx: 5424,
      heightPx: 5424,
      bitDepth: 8,
      reception: null,
      derivedFrom: SOURCE_IDS['2'],
      sizeBytes: 1_000,
      indexedAt: '2026-11-14T12:30:00.000Z',
      checksum: 'c'.repeat(64),
      checksumAlgorithm: 'sha256',
      plugin: 'goes-hrit',
    };
    expect(
      isProductDetail({
        ...detail,
        derivedFromAll: [
          { slot: 'base.red', id: SOURCE_IDS['2'] },
          { slot: 'top', id: SOURCE_IDS['15'] },
        ],
      }),
    ).toBe(true);
    expect(isProductDetail({ ...detail, derivedFromAll: [{ id: SOURCE_IDS['2'] }] })).toBe(false);
    expect(
      isProductDetail({
        ...detail,
        derivedFromAll: [{ slot: '', id: SOURCE_IDS['2'] }],
      }),
    ).toBe(false);
  });
});

describe('the requests', () => {
  it('ask for the catalog with nothing in the query', async () => {
    const request = vi.fn<(path: string, accept: unknown, options?: unknown) => Promise<unknown>>(() => Promise.resolve(null));
    await getComposites({ request } as never);
    expect(request.mock.calls[0]?.[0]).toBe('/api/v1/image-composites');
  });

  it('resolve a recipe or a built-in recipe on the anchor, with nothing else in the body', async () => {
    const request = vi.fn<(path: string, accept: unknown, options?: { method?: string; body?: unknown }) => Promise<unknown>>(() =>
      Promise.resolve(null),
    );
    await resolveComposite({ request } as never, { recipeId: 'fc-day-ir-night' }, ANCHOR);
    await resolveComposite({ request } as never, { recipe: LAYER.recipe }, ANCHOR);
    expect(request.mock.calls[0]?.[0]).toBe('/api/v1/composites/resolve');
    expect(request.mock.calls[0]?.[2]).toEqual({
      method: 'POST',
      body: { recipeId: 'fc-day-ir-night', anchor: ANCHOR },
    });
    expect(request.mock.calls[1]?.[2]).toEqual({
      method: 'POST',
      body: { recipe: LAYER.recipe, anchor: ANCHOR },
    });
  });

  it('store a composite with the recipe and the sources, with the time a full-size composite needs', async () => {
    const request = vi.fn<(path: string, accept: unknown, options?: { method?: string; body?: unknown; timeoutMs?: number }) => Promise<unknown>>(
      () => Promise.resolve(null),
    );
    await saveComposite({ request } as never, BLEND.recipe, sources);
    expect(request.mock.calls[0]?.[0]).toBe('/api/v1/composites');
    expect(request.mock.calls[0]?.[2]).toMatchObject({
      method: 'POST',
      body: { recipe: BLEND.recipe, sources },
    });
    expect(request.mock.calls[0]?.[2]?.timeoutMs).toBeGreaterThan(15_000);
  });
});

describe('the preview of a composite', () => {
  it('posts the recipe, the sources and the size, and reads the picture and its headers', async () => {
    const fetcher = vi.fn<typeof fetch>(() =>
      Promise.resolve(
        new Response(new Uint8Array([1, 2, 3]), {
          headers: {
            'Content-Type': 'image/png',
            'X-Image-Variant': 'composite-preview',
            'X-Image-Channels': '4',
            'X-Image-Width': '1024',
            'X-Image-Height': '1024',
            'X-Source-Width': '5424',
            'X-Source-Height': '5424',
            'X-Image-Reduced': 'true',
          },
        }),
      ),
    );
    const recipe = compositeRecipe('Edited', { type: 'blend', opacity: 2000 });
    const result = await previewComposite(recipe, sources, 1024, new AbortController().signal, fetcher);
    const [path, init] = fetcher.mock.calls[0] ?? [];
    expect(path).toBe('/api/v1/composites/preview');
    expect(init?.method).toBe('POST');
    expect(JSON.parse(typeof init?.body === 'string' ? init.body : '')).toEqual({ recipe, sources, maxSide: 1024 });
    expect(result.ok).toBe(true);
    if (result.ok)
      expect(result.meta).toMatchObject({
        width: 1024,
        sourceWidth: 5424,
        channels: 4,
        reduced: true,
      });
  });

  const failed = (
    code: string,
    status: number,
    fields: { field: string; code: string; message: string }[] = [],
    headers: Record<string, string> = {},
  ) =>
    new Response(
      JSON.stringify({
        error: {
          code,
          class: 'conflict',
          message: 'English sentence.',
          requestId: 'r1',
          fields,
        },
      }),
      {
        status,
        headers: { 'Content-Type': 'application/json', ...headers },
      },
    );

  it('returns a busy answer with its Retry-After, the unavailable day/night merge and a mismatch with the slot it names', async () => {
    const run = (response: Response) => previewComposite(NIGHT.recipe, sources, 1024, new AbortController().signal, () => Promise.resolve(response));
    const busy = await run(failed('image.enhancement_busy', 429, [], { 'Retry-After': '3' }));
    expect(busy.ok).toBe(false);
    if (!busy.ok) {
      expect(busy.error.code).toBe('image.enhancement_busy');
      expect(busy.retryAfterSeconds).toBe(3);
    }
    const unavailable = await run(failed('image.enhancement_unavailable', 422));
    expect(unavailable.ok).toBe(false);
    if (!unavailable.ok) {
      expect(unavailable.error.code).toBe('image.enhancement_unavailable');
      expect(unavailable.error.status).toBe(422);
    }
    const mismatch = await run(failed('image.composition_mismatch', 409, [{ field: 'sources.top', code: 'time_apart', message: 'm' }]));
    expect(mismatch.ok).toBe(false);
    if (!mismatch.ok) expect(mismatch.error.fields[0]?.field).toBe('sources.top');
  });

  it('rejects when the request is cancelled', async () => {
    const controller = new AbortController();
    controller.abort();
    await expect(
      previewComposite(BLEND.recipe, sources, 1024, controller.signal, () => Promise.reject(new DOMException('aborted', 'AbortError'))),
    ).rejects.toThrow();
  });
});

describe('the fields the server names', () => {
  const field = (name: string, code = 'parameter') => ({
    field: name,
    code,
    message: 'm',
  });

  it('go to the control of the mode they are about', () => {
    const sorted = sortCompositeProblems('image.invalid_recipe', [
      field('mode.opacity'),
      field('mode.key', 'step'),
      field('mode.key.colour'),
      field('mode.key.tolerance'),
      field('mode.twilightLow'),
      field('mode.twilightHigh'),
      field('mode', 'invalid_combination'),
      field('mode.type', 'missing'),
    ]);
    expect(sorted.mode.opacity?.field).toBe('mode.opacity');
    expect(sorted.mode.key?.code).toBe('step');
    expect(sorted.mode.colour?.field).toBe('mode.key.colour');
    expect(sorted.mode.tolerance?.field).toBe('mode.key.tolerance');
    expect(sorted.mode.twilightLow?.field).toBe('mode.twilightLow');
    expect(sorted.mode.twilightHigh?.field).toBe('mode.twilightHigh');
    expect(sorted.mode.other.map((problem) => problem.field)).toEqual(['mode', 'mode.type']);
    expect(modeHasProblems(sorted.mode)).toBe(true);
  });

  it('go to the slot, the renditions or the recipe as a whole', () => {
    const sorted = sortCompositeProblems('image.composition_mismatch', [
      field('sources.base.red', 'time_apart'),
      field('sources.top', 'source_incomplete'),
      field('sources.all', 'shape_different'),
      field('top.chain[0].parameters.table', 'parameter'),
      field('base.composition.roles.red.channel', 'channel'),
      field('base', 'step'),
      field('name', 'name'),
    ]);
    expect(Object.keys(sorted.sources)).toEqual(['base.red', 'top']);
    expect(sorted.sources['base.red']?.code).toBe('time_apart');
    expect(sorted.sourcesGeneral.map((problem) => problem.code)).toEqual(['shape_different']);
    expect(sorted.renditions.map((problem) => problem.field)).toEqual([
      'top.chain[0].parameters.table',
      'base.composition.roles.red.channel',
      'base',
    ]);
    expect(sorted.general.map((problem) => problem.field)).toEqual(['name']);
    expect(modeHasProblems(sorted.mode)).toBe(false);
  });

  it('are left alone for any other kind of error', () => {
    expect(sortCompositeProblems('image.enhancement_busy', [field('mode.opacity')])).toBe(NO_COMPOSITE_PROBLEMS);
    expect(sortCompositeProblems('image.enhancement_unavailable', [])).toBe(NO_COMPOSITE_PROBLEMS);
  });
});
