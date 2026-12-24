// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import {
  chainOf,
  deleteRecipe,
  fetchCompositions,
  fetchScanSiblings,
  isCompositionCatalog,
  isPutRecipeResult,
  isRecipe,
  isResolution,
  isSavedComposition,
  isSavedRecipe,
  isScanSiblings,
  previewComposition,
  putRecipe,
  resolveComposition,
  saveComposition,
} from './composition';
import { isEnhancementList, isSavedEnhancement } from './enhancement';
import { isProductDetail } from './guards';
import { ANCHOR, SOURCE_IDS, catalog, compositionVersion, EXAMPLE, recipe, resolution, savedComposition, savedRecipe, siblings } from '../test/compositionFixtures';

const product = (changes: Record<string, unknown> = {}) => ({
  id: 'dd'.repeat(16),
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
  derivedFrom: SOURCE_IDS['7'],
  sizeBytes: 1_000,
  indexedAt: '2026-11-14T12:30:00.000Z',
  checksum: 'c'.repeat(64),
  checksumAlgorithm: 'sha256',
  plugin: 'goes-hrit',
  ...changes,
});

describe('the guards of the composition resources', () => {
  it('accept the catalog, the siblings, the resolution and the answers of the library', () => {
    expect(isCompositionCatalog(catalog())).toBe(true);
    expect(isScanSiblings(siblings())).toBe(true);
    expect(isResolution(resolution(recipe()))).toBe(true);
    expect(isSavedComposition(savedComposition())).toBe(true);
    expect(isSavedRecipe(savedRecipe())).toBe(true);
    expect(isPutRecipeResult({ created: true, recipe: savedRecipe() })).toBe(true);
    expect(isRecipe(EXAMPLE.recipe)).toBe(true);
  });

  it('read a recipe whose steps carry no parameters, as the examples are written', () => {
    expect(isRecipe(recipe({ finish: [{ id: 'invert' }] }))).toBe(true);
    expect(chainOf([{ id: 'invert' }, { id: 'gamma', version: 1, parameters: { gamma: 120 } }])).toEqual([
      { id: 'invert', parameters: {} },
      { id: 'gamma', version: 1, parameters: { gamma: 120 } },
    ]);
  });

  it('read a recipe of differences of channels, and refuse a malformed one (task 437)', () => {
    // As the server writes the built-in recipe `nighttime-microphysics`: the blue term has no `minus`.
    const terms = {
      red: { plus: 'red', minus: 'green', from: -6700, to: 2600 },
      green: { plus: 'green', minus: 'blue', from: -3100, to: 5200 },
      blue: { plus: 'green', from: 243550, to: 292650 },
    };
    const microphysics = { ...recipe(), merge: { kind: 'difference', terms } };
    expect(isRecipe(microphysics)).toBe(true);
    // One refused recipe refuses the whole catalog, and with it the screen.
    expect(isCompositionCatalog({ ...catalog(), examples: [EXAMPLE, { ...EXAMPLE, id: 'nighttime-microphysics', recipe: microphysics }] })).toBe(true);
    const withRed = (red: unknown) => ({ ...recipe(), merge: { kind: 'difference', terms: { ...terms, red } } });
    expect(isRecipe(withRed({ ...terms.red, minus: null }))).toBe(true);
    expect(isRecipe(withRed({ ...terms.red, minus: 'alpha' }))).toBe(false);
    expect(isRecipe(withRed({ ...terms.red, from: 0.5 }))).toBe(false);
    expect(isRecipe(withRed(undefined))).toBe(false);
    expect(isRecipe({ ...recipe(), merge: { kind: 'difference' } })).toBe(false);
    expect(isRecipe({ ...recipe(), merge: { kind: 'other', table: 'wxstar' } })).toBe(false);
  });

  it('refuse a recipe that is not schema 1, has no role or has a step without an identifier', () => {
    const geocolor = { kind: 'geocolor', table: 'usradioguy', curve: null, strength: 100 };
    expect(isRecipe({ ...recipe(), merge: geocolor })).toBe(true);
    expect(isRecipe({ ...recipe(), merge: { ...geocolor, fusion: { colours: 'himawari9-geofusion', strength: 75 } } })).toBe(true);
    expect(isRecipe({ ...recipe(), merge: { ...geocolor, fusion: { gradient: 7 } } })).toBe(false);
    expect(isRecipe({ ...recipe(), merge: { ...geocolor, strength: 'all' } })).toBe(false);
    expect(isRecipe({ ...recipe(), schema: 2 })).toBe(false);
    expect(isRecipe({ ...recipe(), name: 4 })).toBe(false);
    expect(isRecipe({ ...recipe(), roles: { red: { channel: '7' }, green: { channel: '13' } } })).toBe(false);
    expect(isRecipe({ ...recipe(), roles: { ...recipe().roles, blue: { channel: 15 } } })).toBe(false);
    expect(isRecipe({ ...recipe(), finish: [{ parameters: {} }] })).toBe(false);
    expect(isRecipe({ ...recipe(), finish: [{ id: 'gamma', parameters: { gamma: null } }] })).toBe(false);
    expect(isRecipe(null)).toBe(false);
  });

  it('refuse a catalog with a malformed example, saved recipe or limit', () => {
    expect(isCompositionCatalog({ ...catalog(), examples: [{ ...EXAMPLE, example: false }] })).toBe(false);
    expect(isCompositionCatalog({ ...catalog(), examples: [{ ...EXAMPLE, requires: [7] }] })).toBe(false);
    expect(isCompositionCatalog({ ...catalog(), recipes: [{ ...savedRecipe(), example: true }] })).toBe(false);
    expect(isCompositionCatalog({ ...catalog(), recipes: [{ ...savedRecipe(), description: 3 }] })).toBe(false);
    expect(isCompositionCatalog({ ...catalog(), roles: ['red', 'yellow'] })).toBe(false);
    expect(isCompositionCatalog({ ...catalog(), limits: { ...catalog().limits, maxRecipes: -1 } })).toBe(false);
    expect(isCompositionCatalog({ ...catalog(), toleranceSeconds: '60' })).toBe(false);
  });

  it('refuse siblings without an offset, a usable flag or a reason of the right shape', () => {
    const base = siblings();
    const first = base.items[0];
    if (first === undefined) throw new Error('fixture');
    expect(isScanSiblings({ ...base, items: [{ ...first, offsetMs: 1.5 }] })).toBe(false);
    expect(isScanSiblings({ ...base, items: [{ ...first, usable: 'yes' }] })).toBe(false);
    expect(isScanSiblings({ ...base, items: [{ ...first, reason: { code: 7 } }] })).toBe(false);
    expect(isScanSiblings({ ...base, items: [{ ...first, anchor: undefined }] })).toBe(false);
    expect(isScanSiblings({ ...base, anchor: { id: 'x' } })).toBe(false);
  });

  it('refuse a resolution whose roles do not agree with their status', () => {
    const good = resolution(recipe());
    const [red, ...rest] = good.roles;
    if (red === undefined) throw new Error('fixture');
    // A found role has a product and no reason; a missing or refused one has a reason and no product.
    expect(isResolution({ ...good, roles: [{ ...red, product: undefined }, ...rest] })).toBe(false);
    expect(isResolution({ ...good, roles: [{ ...red, reason: { code: 'x', message: 'm' } }, ...rest] })).toBe(false);
    expect(isResolution({ ...good, roles: [{ role: 'red', channel: '7', status: 'missing' }, ...rest] })).toBe(false);
    expect(isResolution({ ...good, roles: [{ ...red, status: 'maybe' }, ...rest] })).toBe(false);
    expect(isResolution({ ...good, roles: [{ ...red, role: 'yellow' }, ...rest] })).toBe(false);
    expect(isResolution({ ...good, complete: 'yes' })).toBe(false);
  });

  it('refuse a saved composition that is not one: another kind, a chain version or a missing grid', () => {
    const good = savedComposition();
    expect(isSavedComposition({ ...good, kind: 'enhancement' })).toBe(false);
    expect(isSavedComposition({ ...good, gridWidthPx: undefined })).toBe(false);
    expect(isSavedComposition({ ...good, version: compositionVersion({ derivation: 'chain' }) })).toBe(false);
    expect(isSavedComposition({ ...good, created: 'yes' })).toBe(false);
  });
});

describe('the additive members of a stored version', () => {
  it('read the parents of a composition, one of them removed from the index', () => {
    const removed = compositionVersion({
      parents: [
        { role: 'red', id: 'aa'.repeat(16), channel: '7', available: false },
        { role: 'green', id: 'bb'.repeat(16), available: true },
      ],
    });
    expect(isEnhancementList({ items: [removed], maxVersions: 100 })).toBe(true);
    expect(isSavedEnhancement({ created: true, version: removed })).toBe(true);
  });

  it('read a version made before task 104, which has no derivation', () => {
    const old = { ...compositionVersion() };
    for (const member of ['derivation', 'parents', 'recipe', 'recipeDigest']) Reflect.deleteProperty(old, member);
    expect(isEnhancementList({ items: [{ ...old, chain: [] }], maxVersions: 100 })).toBe(true);
    expect(isEnhancementList({ items: [{ ...old, chain: [], derivation: 'chain' }], maxVersions: 100 })).toBe(true);
  });

  it('refuse a composition without parents, with a bad role, a bad derivation or a recipe that is not an object', () => {
    for (const changes of [
      { parents: undefined },
      { parents: [{ role: 'yellow', id: 'x', available: true }] },
      { parents: [{ role: 'red', id: 'x' }] },
      { parents: [{ role: 'red', id: 'x', available: true, channel: 7 }] },
      { derivation: 'mosaic' },
      { recipe: [] },
      { recipeDigest: 4 },
    ]) {
      expect(isEnhancementList({ items: [{ ...compositionVersion(), ...changes }], maxVersions: 100 }), JSON.stringify(changes)).toBe(false);
    }
  });

  it('read the parents of a composition in the detail of a product, and refuse malformed ones', () => {
    const parents = [
      { role: 'red', id: SOURCE_IDS['7'] },
      { role: 'green', id: SOURCE_IDS['13'] },
      { role: 'blue', id: SOURCE_IDS['15'] },
    ];
    expect(isProductDetail(product({ derivedFromAll: parents }))).toBe(true);
    expect(isProductDetail(product())).toBe(true);
    expect(isProductDetail(product({ derivedFromAll: [{ role: 'red' }] }))).toBe(false);
    expect(isProductDetail(product({ derivedFromAll: [{ role: 'cyan', id: 'x' }] }))).toBe(false);
    expect(isProductDetail(product({ derivedFromAll: 'red' }))).toBe(false);
  });
});

describe('the requests', () => {
  it('ask for the catalog and the siblings of the anchor', async () => {
    const request = vi.fn<(path: string, accept: unknown, options?: unknown) => Promise<unknown>>(() => Promise.resolve(null));
    await fetchCompositions({ request } as never);
    await fetchScanSiblings({ request } as never, ANCHOR);
    expect(request.mock.calls.map(([path]) => path)).toEqual(['/api/v1/image-compositions', `/api/v1/products/${ANCHOR}/scan-siblings`]);
  });

  it('resolve a recipe or a saved recipe on the anchor, with nothing else in the body', async () => {
    const request = vi.fn<(path: string, accept: unknown, options?: { method?: string; body?: unknown }) => Promise<unknown>>(() => Promise.resolve(null));
    await resolveComposition({ request } as never, { recipe: recipe() }, ANCHOR);
    await resolveComposition({ request } as never, { recipeId: 'my-clouds' }, ANCHOR);
    expect(request.mock.calls[0]?.[0]).toBe('/api/v1/compositions/resolve');
    expect(request.mock.calls[0]?.[2]).toMatchObject({ method: 'POST', body: { recipe: recipe(), anchor: ANCHOR } });
    expect(request.mock.calls[1]?.[2]).toMatchObject({ method: 'POST', body: { recipeId: 'my-clouds', anchor: ANCHOR } });
  });

  it('store a composition with the recipe and the three sources, with the time a full-size composition needs', async () => {
    const request = vi.fn<(path: string, accept: unknown, options?: { method?: string; body?: unknown; timeoutMs?: number }) => Promise<unknown>>(() => Promise.resolve(null));
    const sources = { red: SOURCE_IDS['7'], green: SOURCE_IDS['13'], blue: SOURCE_IDS['15'] };
    await saveComposition({ request } as never, recipe(), sources);
    expect(request.mock.calls[0]?.[0]).toBe('/api/v1/compositions');
    expect(request.mock.calls[0]?.[2]).toMatchObject({ method: 'POST', body: { recipe: recipe(), sources } });
    expect(request.mock.calls[0]?.[2]?.timeoutMs).toBeGreaterThan(15_000);
  });

  it('write and delete a recipe by its identifier, sending replace only when it is asked for', async () => {
    const request = vi.fn<(path: string, accept: unknown, options?: { method?: string; body?: unknown }) => Promise<unknown>>(() => Promise.resolve(null));
    await putRecipe({ request } as never, 'my-clouds', recipe(), false);
    await putRecipe({ request } as never, 'my-clouds', recipe(), true);
    await deleteRecipe({ request } as never, 'my clouds');
    expect(request.mock.calls[0]?.[2]).toEqual({ method: 'PUT', body: { recipe: recipe() } });
    expect(request.mock.calls[1]?.[2]).toEqual({ method: 'PUT', body: { recipe: recipe(), replace: true } });
    expect(request.mock.calls[0]?.[0]).toBe('/api/v1/composition-recipes/my-clouds');
    expect(request.mock.calls[2]?.[0]).toBe('/api/v1/composition-recipes/my%20clouds');
    expect(request.mock.calls[2]?.[2]).toEqual({ method: 'DELETE' });
  });
});

describe('the preview of a composition', () => {
  const sources = { red: SOURCE_IDS['7'], green: SOURCE_IDS['13'], blue: SOURCE_IDS['15'] };

  it('posts the recipe, the sources and the size, and reads the picture and its headers', async () => {
    const fetcher = vi.fn<typeof fetch>(() =>
      Promise.resolve(
        new Response(new Uint8Array([1, 2, 3]), {
          headers: {
            'Content-Type': 'image/png',
            'X-Image-Variant': 'composition-preview',
            'X-Image-Channels': '3',
            'X-Image-Width': '1024',
            'X-Image-Height': '1024',
            'X-Source-Width': '5424',
            'X-Source-Height': '5424',
            'X-Image-Reduced': 'true',
          },
        }),
      ),
    );
    const result = await previewComposition(recipe(), sources, 1024, new AbortController().signal, fetcher);
    expect(fetcher).toHaveBeenCalledTimes(1);
    const [path, init] = fetcher.mock.calls[0] ?? [];
    expect(path).toBe('/api/v1/compositions/preview');
    expect(init?.method).toBe('POST');
    expect(JSON.parse(typeof init?.body === 'string' ? init.body : '')).toEqual({ recipe: recipe(), sources, maxSide: 1024 });
    expect(result.ok).toBe(true);
    if (result.ok) expect(result.meta).toMatchObject({ width: 1024, sourceWidth: 5424, channels: 3, reduced: true });
  });

  it('returns a busy answer with its Retry-After and a mismatch with the role it names', async () => {
    const busy = new Response(JSON.stringify({ error: { code: 'image.enhancement_busy', class: 'resource_limit_exceeded', message: 'm', requestId: 'r1' } }), {
      status: 429,
      headers: { 'Content-Type': 'application/json', 'Retry-After': '3' },
    });
    const first = await previewComposition(recipe(), sources, 1024, new AbortController().signal, () => Promise.resolve(busy));
    expect(first.ok).toBe(false);
    if (!first.ok) {
      expect(first.error.code).toBe('image.enhancement_busy');
      expect(first.retryAfterSeconds).toBe(3);
    }
    const mismatch = new Response(
      JSON.stringify({
        error: {
          code: 'image.composition_mismatch',
          class: 'conflict',
          message: 'm',
          requestId: 'r2',
          fields: [{ field: 'sources.blue', code: 'time_apart', message: 'The blue source is too far in time.' }],
        },
      }),
      { status: 409, headers: { 'Content-Type': 'application/json' } },
    );
    const second = await previewComposition(recipe(), sources, 1024, new AbortController().signal, () => Promise.resolve(mismatch));
    expect(second.ok).toBe(false);
    if (!second.ok) {
      expect(second.error.code).toBe('image.composition_mismatch');
      expect(second.error.fields[0]?.field).toBe('sources.blue');
      expect(second.retryAfterSeconds).toBeNull();
    }
  });

  it('rejects when the request is cancelled', async () => {
    const controller = new AbortController();
    controller.abort();
    await expect(
      previewComposition(recipe(), sources, 1024, controller.signal, () => Promise.reject(new DOMException('aborted', 'AbortError'))),
    ).rejects.toThrow();
  });
});
