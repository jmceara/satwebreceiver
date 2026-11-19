// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { CompositeCatalog, CompositeMode, CompositeRecipe, CompositeServices, CompositeSources, SavedComposite } from '../../api/composite';
import type { CompositionServices } from '../../api/composition';
import type { EnhancementVersion, OperationInfo, OperationList } from '../../api/enhancement';
import type { ProductDetail } from '../../api/types';
import { ANCHOR, SOURCE_IDS } from '../../test/compositionFixtures';
import {
  BLEND,
  COMPOSITE_ID,
  LAYER,
  NIGHT,
  ODD,
  compositeCatalog,
  compositeResolution,
  compositeVersion,
  savedComposite,
} from '../../test/compositeFixtures';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageEnhancementPage, type EnhancementServices } from './ImageEnhancementPage';

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

function product(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: ANCHOR,
    satellite: 'goes-19',
    channel: '13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:00:00.000Z',
    timeFromReception: false,
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 10,
    reception: 'goes19',
    sizeBytes: 29_400_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    ...changes,
  };
}

const op = (id: string, parameters: OperationInfo['parameters'] = []): OperationInfo => ({
  id,
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters,
});
const OPERATIONS: OperationList = {
  operations: [op('invert')],
  maxSteps: 16,
  minPreviewSide: 64,
  maxPreviewSide: 2048,
};

const bodyOf = (init: RequestInit | undefined): string => (typeof init?.body === 'string' ? init.body : '');
const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

function pictureResponse(width = 1024, channels = 3): Response {
  return new Response(PNG, {
    headers: {
      'Content-Type': 'image/png',
      'X-Image-Variant': 'composite-preview',
      'X-Image-Channels': String(channels),
      'X-Image-Width': String(width),
      'X-Image-Height': String(width),
      'X-Source-Width': '5424',
      'X-Source-Height': '5424',
      'X-Image-Reduced': 'true',
    },
  });
}

function failure(
  code: string,
  status: number,
  fields: { field: string; code: string; message: string }[] = [],
  headers: Record<string, string> = {},
): Response {
  return new Response(
    JSON.stringify({
      error: {
        code,
        class: 'conflict',
        message: 'The server sentence.',
        requestId: 'req-1',
        fields,
      },
    }),
    {
      status,
      headers: { 'Content-Type': 'application/json', ...headers },
    },
  );
}

interface PreviewBody {
  recipe: CompositeRecipe;
  sources: CompositeSources;
  maxSide: number;
}

interface Options {
  readonly product?: ProductDetail;
  readonly catalog?: CompositeCatalog;
  readonly versions?: EnhancementVersion[];
  readonly composite?: boolean;
  readonly composition?: boolean;
  readonly preview?: (body: PreviewBody, call: number) => Promise<Response> | Response;
  readonly resolve?: CompositeServices['resolve'];
  readonly save?: (recipe: CompositeRecipe, sources: CompositeSources) => Promise<SavedComposite>;
  readonly debounceMs?: number;
  readonly busyDelayMs?: number;
}

function harness(options: Options = {}) {
  let call = 0;
  const catalog = options.catalog ?? compositeCatalog();
  const composite = {
    getComposites: vi.fn<CompositeServices['getComposites']>(() => Promise.resolve(catalog)),
    resolve: vi.fn<CompositeServices['resolve']>(
      options.resolve ??
        ((subject) => {
          const found = 'recipeId' in subject ? catalog.examples.find((example) => example.id === subject.recipeId) : undefined;
          return found === undefined ? Promise.reject(new Error('not used')) : Promise.resolve(compositeResolution(found.recipe));
        }),
    ),
    saveComposite: vi.fn<CompositeServices['saveComposite']>((recipe, sources) =>
      options.save === undefined ? Promise.resolve(savedComposite()) : options.save(recipe, sources),
    ),
  };
  const composition: CompositionServices = {
    getCompositions: () => Promise.reject(new Error('not used here')),
    getScanSiblings: () => Promise.reject(new Error('not used here')),
    resolve: () => Promise.reject(new Error('not used here')),
    saveComposition: () => Promise.reject(new Error('not used here')),
    putRecipe: () => Promise.reject(new Error('not used here')),
    deleteRecipe: () => Promise.reject(new Error('not used here')),
  };
  const stored = [...(options.versions ?? [])];
  const getEnhancements = vi.fn<EnhancementServices['api']['getEnhancements']>(() => Promise.resolve({ items: [...stored], maxVersions: 100 }));
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = urlOf(input);
    if (url.endsWith('/composites/preview')) {
      call += 1;
      const body = JSON.parse(bodyOf(init)) as PreviewBody;
      return Promise.resolve((options.preview ?? (() => pictureResponse()))(body, call));
    }
    return Promise.resolve(
      new Response(PNG, {
        headers: {
          'Content-Type': 'image/png',
          'X-Image-Variant': 'display-rendition',
        },
      }),
    );
  });
  const services: EnhancementServices = {
    api: {
      getProduct: vi.fn(() => Promise.resolve(options.product ?? product())),
      getImageOperations: () => Promise.resolve(OPERATIONS),
      getEnhancements,
      saveEnhancement: () => Promise.reject(new Error('not used here')),
      getImageTables: () =>
        Promise.resolve({
          builtin: [],
          imported: [],
          limits: {
            maxBytes: 65_536,
            maxStrip: 4096,
            maxImported: 32,
            maxTextBytes: 8192,
            maxName: 64,
          },
        }),
      importImageTable: () => Promise.reject(new Error('not used here')),
      deleteImageTable: () => Promise.reject(new Error('not used here')),
    },
    ...(options.composite === false ? {} : { composite }),
    ...(options.composition === true ? { composition } : {}),
    fetcher,
    debounceMs: options.debounceMs ?? 5,
    busyDelayMs: options.busyDelayMs ?? 5,
    retryDelayMs: 0,
  };
  const previews = () =>
    fetcher.mock.calls.filter(([input]) => urlOf(input).endsWith('/composites/preview')).map(([, init]) => JSON.parse(bodyOf(init)) as PreviewBody);
  return { services, composite, getEnhancements, fetcher, previews, stored };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR', inComposite = true) {
  const router = createMemoryRouter(
    [
      {
        path: '/image-enhancement',
        element: <ImageEnhancementPage services={h.services} />,
      },
      { path: '/image-viewer', element: <p>the viewer</p> },
      { path: '/image-gallery', element: <p>the gallery</p> },
    ],
    { initialEntries: [`/image-enhancement?product=${ANCHOR}&page=2&size=24`] },
  );
  const view = render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  const user = userEvent.setup();
  if (inComposite) {
    await user.click(
      screen.getByRole('tab', {
        name: language === 'pt-BR' ? 'Composto' : 'Composite',
      }),
    );
    await settle();
    await settle();
  }
  return { router, user, ...view };
}

async function chooseRecipe(user: ReturnType<typeof userEvent.setup>, title = BLEND.title) {
  await user.selectOptions(screen.getByLabelText('Recipe'), title);
  await settle();
  await settle();
}

const slot = (name: string): HTMLElement => {
  const found = document.querySelector<HTMLElement>(`[data-slot="${name}"]`);
  if (found === null) throw new Error(`no section for ${name}`);
  return found;
};

/** The sources a preview of the example asks for: the scan gives channel 2, 13 and 15 these files. */
const SOURCES: CompositeSources = {
  'base.red': SOURCE_IDS['2'],
  'base.green': ANCHOR,
  'base.blue': ANCHOR,
  top: SOURCE_IDS['15'],
};

const lastPreview = (h: ReturnType<typeof harness>): PreviewBody => {
  const found = h.previews().at(-1);
  if (found === undefined) throw new Error('no preview was asked for');
  return found;
};

const typeInto = (label: string, value: string) => {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
};

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', {
    value: () => `blob:test/${String((next += 1))}`,
    configurable: true,
  });
  Object.defineProperty(URL, 'revokeObjectURL', {
    value: () => undefined,
    configurable: true,
  });
});

afterEach(() => {
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the composite mode of the Image Enhancement screen', () => {
  it('is a third mode beside the operation chain and the RGB composition, and the chain keeps what was edited', async () => {
    const h = harness({ composition: true });
    const { user } = await open(h, undefined, false);
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['Operation chain', 'RGB composition', 'Composite']);
    await user.selectOptions(screen.getByLabelText('Operation'), 'Invert');
    await user.click(screen.getByRole('button', { name: 'Add step' }));
    await user.click(screen.getByRole('tab', { name: 'Composite' }));
    await settle();
    expect(screen.getByRole('tab', { name: 'Composite' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('heading', { name: 'Chain of operations' })).not.toBeInTheDocument();
    expect(h.composite.getComposites).toHaveBeenCalled();
    await user.click(screen.getByRole('tab', { name: 'Operation chain' }));
    expect(screen.getByRole('heading', { name: /Invert/ })).toBeInTheDocument();
  });

  it('is the second mode when the services cannot make an RGB composition, and operable from the keyboard', async () => {
    const h = harness();
    const { user } = await open(h, undefined, false);
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['Operation chain', 'Composite']);
    screen.getByRole('tab', { name: 'Operation chain' }).focus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByRole('tab', { name: 'Composite' })).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{ArrowLeft}');
    expect(screen.getByRole('tab', { name: 'Operation chain' })).toHaveAttribute('aria-selected', 'true');
  });

  it('is not offered when the services cannot make a composite: the RGB composition stays, and without both there is no tab list', async () => {
    const withoutComposite = harness({ composite: false, composition: true });
    const first = await open(withoutComposite, undefined, false);
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['Operation chain', 'RGB composition']);
    first.unmount();
    const neither = harness({ composite: false });
    await open(neither, undefined, false);
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Chain of operations' })).toBeInTheDocument();
  });

  it('keeps the recipe and the mode chosen when the screen goes to another mode and back', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user);
    typeInto('Opacity of the top (%)', '20');
    await user.click(screen.getByRole('tab', { name: 'Operation chain' }));
    await user.click(screen.getByRole('tab', { name: 'Composite' }));
    await settle();
    await settle();
    expect(screen.getByLabelText('Recipe')).toHaveValue(BLEND.id);
    expect(screen.getByLabelText('Opacity of the top (%)')).toHaveValue('20.00');
  });

  it('refuses a derived version as the anchor, and says why instead of offering sources that cannot be used', async () => {
    const h = harness({
      product: product({
        productType: 'enhanced',
        derivedFrom: 'ee'.repeat(16),
      }),
    });
    await open(h);
    expect(screen.getByText('A derived version cannot be a source')).toBeInTheDocument();
    expect(h.composite.getComposites).not.toHaveBeenCalled();
    expect(screen.queryByLabelText('Recipe')).not.toBeInTheDocument();
  });

  it('starts with no recipe chosen and asks for nothing: no file is looked for and no picture is made', async () => {
    const h = harness();
    await open(h);
    expect(h.composite.resolve).not.toHaveBeenCalled();
    expect(h.previews()).toEqual([]);
    expect(screen.getByText('Choose a recipe to see the picture.')).toBeInTheDocument();
    expect(screen.getByText('Choose a recipe to see which files of the scan it is made from.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save composite' })).toBeDisabled();
    expect(
      screen.getByText('Choose a recipe to save a composite.', {
        selector: '#composite-save-reason',
      }),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText('Opacity of the top (%)')).not.toBeInTheDocument();
  });
});

describe('the recipe', () => {
  it('is chosen from the built-in recipes, each said to be a visual enhancement and not a calibrated product, with its credit', async () => {
    const h = harness();
    const { user } = await open(h);
    const select = screen.getByLabelText('Recipe');
    const group = within(select).getByRole('group', {
      name: 'Built-in recipes (visual enhancements, not calibrated products)',
    });
    expect(
      within(group)
        .getAllByRole('option')
        .map((option) => option.textContent),
    ).toEqual(['False colour + IR cold tops (blend)', 'False colour + IR cold tops (layer)', 'False colour day / IR night']);
    await chooseRecipe(user);
    const note = screen
      .getByText('Visual enhancement, not a calibrated product', {
        selector: '.alert-title',
      })
      .closest('.alert');
    if (!(note instanceof HTMLElement)) throw new Error('note');
    expect(
      within(note).getByText(
        /^Visual enhancement, not a calibrated product\. The false colour \(channels 2 and 13\) with the enhanced infrared of channel 15/,
      ),
    ).toBeInTheDocument();
    expect(within(note).getByText('Needs the channels 2, 13, 15.')).toBeInTheDocument();
    expect(within(note).getByText('Credit: wx-star table by the Goestools authors; gradients by SatDump.')).toBeInTheDocument();
  });

  it('is resolved on the scan of the anchor by its identifier, and a recipe without a credit shows none', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user, NIGHT.title);
    expect(h.composite.resolve).toHaveBeenLastCalledWith({ recipeId: 'fc-day-ir-night' }, ANCHOR, expect.anything());
    expect(screen.queryByText(/^Credit:/)).not.toBeInTheDocument();
  });

  it('is shown with the title and the note the server gave when it has no translation', async () => {
    const strange = {
      ...BLEND,
      id: 'a-new-one',
      title: 'A recipe of a later server',
      note: 'Visual enhancement, not a calibrated product. Of a later server.',
    };
    const h = harness({
      catalog: compositeCatalog({ examples: [strange] }),
      resolve: () => Promise.resolve(compositeResolution(strange.recipe)),
    });
    const { user } = await open(h);
    await chooseRecipe(user, 'A recipe of a later server');
    expect(screen.getByText('Visual enhancement, not a calibrated product. Of a later server.')).toBeInTheDocument();
  });

  it('shows the error of a catalog that could not be read, with a way to try again', async () => {
    const h = harness();
    h.composite.getComposites.mockRejectedValueOnce(new Error('down'));
    await open(h);
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(screen.getByLabelText('Recipe')).toBeInTheDocument();
  });
});

describe('the sources of the slots', () => {
  it('are found through the resolution of the recipe on the scan of the anchor, each slot named with its channel and time offset', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(
      within(slot('base.red')).getByRole('heading', {
        name: 'Base · Red · Channel 2',
      }),
    ).toBeInTheDocument();
    expect(
      within(slot('base.green')).getByRole('heading', {
        name: 'Base · Green · Channel 13',
      }),
    ).toBeInTheDocument();
    expect(
      within(slot('base.blue')).getByRole('heading', {
        name: 'Base · Blue · Channel 13',
      }),
    ).toBeInTheDocument();
    expect(within(slot('top')).getByRole('heading', { name: 'Top · Channel 15' })).toBeInTheDocument();
    expect(within(slot('base.red')).getByText('Found')).toBeInTheDocument();
    expect(within(slot('base.red')).getByText(/Scan time Nov 14, 2026, 12:00:00 UTC, -1 s from this image\./)).toBeInTheDocument();
    expect(within(slot('base.green')).getByText(/, 0 s from this image\./)).toBeInTheDocument();
    expect(within(slot('top')).getByText(/, \+4 s from this image\./)).toBeInTheDocument();
    const link = within(slot('top')).getByRole('link', {
      name: 'Open the Top source in the viewer',
    });
    expect(link).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${SOURCE_IDS['15']}`);
    // The visible text is the accessible name (WCAG 2.5.3).
    expect(link).toHaveTextContent('Open the Top source in the viewer');
    expect(link).not.toHaveAttribute('aria-label');
    expect(within(slot('top')).getByText(/The raw counts of an infrared channel are inverted/)).toBeInTheDocument();
    expect(within(slot('base.red')).queryByText(/The raw counts of an infrared channel are inverted/)).not.toBeInTheDocument();
  });

  it('say what each is for in the mode of the recipe: the picture underneath and the one laid over, the day side and the night side', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(within(slot('base.red')).getByText('The picture underneath.')).toBeInTheDocument();
    expect(within(slot('top')).getByText('Laid over the base at the opacity below.')).toBeInTheDocument();
    await chooseRecipe(user, NIGHT.title);
    expect(within(slot('base.red')).getByText('The day side: shown where the sun is up.')).toBeInTheDocument();
    expect(within(slot('top')).getByText('The night side: shown where the sun is down.')).toBeInTheDocument();
  });

  it('show a slot the scan has no file for, and one it refuses, each with its reason, and nothing is previewed or saved', async () => {
    const h = harness({ catalog: compositeCatalog({ examples: [ODD] }) });
    const { user } = await open(h);
    await chooseRecipe(user, 'Odd channels');
    expect(within(slot('base')).getByRole('heading', { name: 'Base · Channel 8' })).toBeInTheDocument();
    expect(within(slot('base')).getByText('Missing')).toBeInTheDocument();
    expect(within(slot('base')).getByText('No complete original of channel 8 was received in this scan.')).toBeInTheDocument();
    expect(within(slot('top')).getByText('Refused')).toBeInTheDocument();
    expect(
      within(slot('top')).getByText('The file was received incomplete, so it cannot be a source: the missing part would be black in the picture.'),
    ).toBeInTheDocument();
    expect(h.previews()).toEqual([]);
    expect(screen.getByText(/The preview starts when the scan gives every source a file/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save composite' })).toBeDisabled();
    expect(screen.getByText('Every source needs a file from the scan. See the sources for what is missing.')).toBeInTheDocument();
  });

  it('show the reason the files do not belong together, translated from its code, and the server sentence for a code it does not know', async () => {
    const refuse =
      (code: string): CompositeServices['resolve'] =>
      (subject) => {
        const base = compositeResolution('recipe' in subject ? subject.recipe : BLEND.recipe);
        return Promise.resolve({
          ...base,
          complete: false,
          slots: base.slots.map((entry) =>
            entry.slot === 'top'
              ? {
                  ...entry,
                  status: 'refused' as const,
                  product: undefined,
                  reason: { code, message: 'English sentence of the server.' },
                }
              : entry,
          ),
        });
      };
    const first = harness({ resolve: refuse('time_apart') });
    const one = await open(first);
    await chooseRecipe(one.user);
    expect(within(slot('top')).getByText('The scan time is more than 60 s from another source, so it is not the same scan.')).toBeInTheDocument();
    expect(first.previews()).toEqual([]);
    one.unmount();
    const second = harness({ resolve: refuse('region_different') });
    const two = await open(second);
    await chooseRecipe(two.user);
    expect(within(slot('top')).getByText('The file is of another region than the other sources.')).toBeInTheDocument();
    two.unmount();
    const third = harness({ resolve: refuse('brand_new') });
    const last = await open(third);
    await chooseRecipe(last.user);
    expect(within(slot('top')).getByText('English sentence of the server.')).toBeInTheDocument();
  });

  it('show the error of a resolution that failed, with a way to try again', async () => {
    const resolve = vi.fn<CompositeServices['resolve']>();
    resolve.mockRejectedValueOnce(new Error('down'));
    resolve.mockImplementation((subject) => Promise.resolve(compositeResolution('recipe' in subject ? subject.recipe : BLEND.recipe)));
    const h = harness({ resolve });
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(
      within(screen.getByRole('heading', { name: 'Sources' }).closest('.card') as HTMLElement).getByText('The data could not be loaded'),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    await settle();
    expect(within(slot('top')).getByText('Found')).toBeInTheDocument();
  });
});

describe('the mode of a blend', () => {
  it('starts from the opacity of the recipe, as a slider and a number in percent', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(screen.getByRole('heading', { name: 'Blend' })).toBeInTheDocument();
    expect(screen.getByLabelText('Opacity of the top (%)')).toHaveValue('55.00');
    const slider = screen.getByRole('slider', {
      name: 'Opacity of the top, slider',
    });
    expect(slider).toHaveValue('5500');
    expect(slider).toHaveAttribute('max', '10000');
    expect(screen.queryByRole('button', { name: 'Restore the mode of the recipe' })).not.toBeInTheDocument();
  });

  it('is previewed with the edited mode and the renditions of the recipe untouched, one file for each slot', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user);
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    expect(lastPreview(h)).toEqual({
      recipe: BLEND.recipe,
      sources: SOURCES,
      maxSide: expect.any(Number) as number,
    });
    typeInto('Opacity of the top (%)', '20');
    await waitFor(() => {
      expect(h.previews().length).toBe(2);
    });
    const body = lastPreview(h);
    expect(body.recipe.mode).toEqual({ type: 'blend', opacity: 2000 });
    expect(body.recipe.base).toEqual(BLEND.recipe.base);
    expect(body.recipe.top).toEqual(BLEND.recipe.top);
    expect(body.recipe.name).toBe(BLEND.recipe.name);
    expect(body.sources).toEqual(SOURCES);
    // The slider moves the same value.
    fireEvent.change(screen.getByRole('slider', { name: 'Opacity of the top, slider' }), { target: { value: '8000' } });
    await waitFor(() => {
      expect(lastPreview(h).recipe.mode).toEqual({
        type: 'blend',
        opacity: 8000,
      });
    });
    expect(screen.getByLabelText('Opacity of the top (%)')).toHaveValue('80.00');
  });

  it('says when the mode is not the one the recipe came with, and puts it back', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user);
    typeInto('Opacity of the top (%)', '20');
    expect(screen.getByText(/This is not the mode the recipe came with/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Restore the mode of the recipe' }));
    expect(screen.getByLabelText('Opacity of the top (%)')).toHaveValue('55.00');
    expect(screen.queryByText(/This is not the mode the recipe came with/)).not.toBeInTheDocument();
  });

  it('marks a value outside the range, a text that is not a number, and asks for nothing until they are fixed', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user);
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    typeInto('Opacity of the top (%)', '120');
    const input = screen.getByLabelText('Opacity of the top (%)');
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('Use a value from 0.00 to 100.00.')).toBeInTheDocument();
    expect(screen.getByText(/A value is not valid yet, so the preview is not updated/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save composite' })).toBeDisabled();
    expect(screen.getByText('Fix the marked values to save.')).toBeInTheDocument();
    await settle();
    expect(h.previews().length).toBe(1);
    typeInto('Opacity of the top (%)', 'abc');
    expect(screen.getByText('Enter a number.')).toBeInTheDocument();
    typeInto('Opacity of the top (%)', '100');
    await waitFor(() => {
      expect(h.previews().length).toBe(2);
    });
    expect(lastPreview(h).recipe.mode).toEqual({
      type: 'blend',
      opacity: 10_000,
    });
    expect(screen.queryByText('Use a value from 0.00 to 100.00.')).not.toBeInTheDocument();
  });
});

describe('the mode of a layer', () => {
  it('keys on the transparency of the top, with a note that says what that needs', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user, LAYER.title);
    expect(screen.getByRole('heading', { name: 'Layer' })).toBeInTheDocument();
    expect(screen.getByLabelText('What counts as empty in the top')).toHaveValue('alpha');
    expect(screen.getByText(/This needs a top with transparency/)).toBeInTheDocument();
    expect(screen.queryByLabelText('Key colour')).not.toBeInTheDocument();
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    expect(lastPreview(h).recipe.mode).toEqual({
      type: 'layer',
      key: { type: 'alpha' },
    });
  });

  it('can key on a colour with a tolerance, and the preview carries both', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user, LAYER.title);
    await user.selectOptions(screen.getByLabelText('What counts as empty in the top'), 'A colour');
    await waitFor(() => {
      expect(lastPreview(h).recipe.mode).toEqual({
        type: 'layer',
        key: { type: 'colour', colour: '#000000', tolerance: 16 },
      });
    });
    typeInto('Key colour', '#ff7f00');
    typeInto('Tolerance', '30');
    await waitFor(() => {
      expect(lastPreview(h).recipe.mode).toEqual({
        type: 'layer',
        key: { type: 'colour', colour: '#ff7f00', tolerance: 30 },
      });
    });
    // The swatch moves the same value.
    fireEvent.change(screen.getByLabelText('Pick the key colour'), {
      target: { value: '#00ff00' },
    });
    await waitFor(() => {
      expect(lastPreview(h).recipe.mode).toEqual({
        type: 'layer',
        key: { type: 'colour', colour: '#00ff00', tolerance: 30 },
      });
    });
    expect(screen.getByLabelText('Key colour')).toHaveValue('#00ff00');
    expect(screen.getByLabelText('Tolerance')).toHaveValue('30');
    await user.selectOptions(screen.getByLabelText('What counts as empty in the top'), 'Its transparency');
    await waitFor(() => {
      expect(lastPreview(h).recipe.mode).toEqual({
        type: 'layer',
        key: { type: 'alpha' },
      });
    });
  });

  it('marks a colour that is not #rrggbb and a tolerance over 255, and asks for nothing until they are fixed', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user, LAYER.title);
    await user.selectOptions(screen.getByLabelText('What counts as empty in the top'), 'A colour');
    await waitFor(() => {
      expect(h.previews().length).toBe(2);
    });
    typeInto('Key colour', '#12');
    expect(screen.getByLabelText('Key colour')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('Use a colour of the form #rrggbb.')).toBeInTheDocument();
    typeInto('Tolerance', '300');
    expect(screen.getByText('Use a value from 0 to 255.')).toBeInTheDocument();
    await settle();
    expect(h.previews().length).toBe(2);
    expect(screen.getByRole('button', { name: 'Save composite' })).toBeDisabled();
    typeInto('Key colour', '#123456');
    typeInto('Tolerance', '255');
    await waitFor(() => {
      expect(h.previews().length).toBe(3);
    });
    expect(lastPreview(h).recipe.mode).toEqual({
      type: 'layer',
      key: { type: 'colour', colour: '#123456', tolerance: 255 },
    });
  });
});

describe('the mode of a day/night merge', () => {
  it('shows the twilight band in degrees with one decimal, and says where the sun elevation comes from', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user, NIGHT.title);
    expect(screen.getByRole('heading', { name: 'Day / night merge' })).toBeInTheDocument();
    expect(screen.getByLabelText('Twilight lower limit: sun elevation (°)')).toHaveValue('0.0');
    expect(screen.getByLabelText('Twilight upper limit: sun elevation (°)')).toHaveValue('8.0');
    expect(
      screen.getByText(/computed from the navigation of the image at the scan start time\. A pixel off the disk counts as night/),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('slider', {
        name: 'Twilight lower limit: sun elevation, slider',
      }),
    ).toHaveAttribute('min', '-180');
    expect(
      screen.getByRole('slider', {
        name: 'Twilight upper limit: sun elevation, slider',
      }),
    ).toHaveAttribute('max', '900');
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    expect(lastPreview(h).recipe.mode).toEqual({
      type: 'dayNight',
      twilightLow: 0,
      twilightHigh: 80,
    });
  });

  it('sends the elevations in tenths of a degree, and a decimal comma is read', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user, NIGHT.title);
    typeInto('Twilight lower limit: sun elevation (°)', '-6,5');
    typeInto('Twilight upper limit: sun elevation (°)', '12.5');
    await waitFor(() => {
      expect(lastPreview(h).recipe.mode).toEqual({
        type: 'dayNight',
        twilightLow: -65,
        twilightHigh: 125,
      });
    });
  });

  it('asks for the lower limit to be below the upper one, and for elevations within the limits, before asking the server anything', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseRecipe(user, NIGHT.title);
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    typeInto('Twilight lower limit: sun elevation (°)', '9');
    expect(screen.getByText('The lower limit of the twilight must be below the upper limit.')).toBeInTheDocument();
    expect(screen.getByLabelText('Twilight upper limit: sun elevation (°)')).toHaveAttribute('aria-invalid', 'true');
    typeInto('Twilight lower limit: sun elevation (°)', '-19');
    expect(screen.getByText('Use a value from -18.0 to 90.0.')).toBeInTheDocument();
    await settle();
    expect(h.previews().length).toBe(1);
    expect(screen.getByRole('button', { name: 'Save composite' })).toBeDisabled();
    typeInto('Twilight lower limit: sun elevation (°)', '-3');
    await waitFor(() => {
      expect(h.previews().length).toBe(2);
    });
    expect(lastPreview(h).recipe.mode).toEqual({
      type: 'dayNight',
      twilightLow: -30,
      twilightHigh: 80,
    });
  });
});

describe('the preview', () => {
  it('shows the picture the server made, of what size, and an RGBA one is said to carry transparency', async () => {
    const h = harness({ preview: () => pictureResponse(777, 4) });
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(
      await screen.findByRole('img', {
        name: 'Preview of the composite False colour + IR cold tops (blend).',
      }),
    ).toBeInTheDocument();
    expect(screen.getByText(/Preview 777 × 777 px of an image of 5,424 × 5,424 px\./)).toBeInTheDocument();
    expect(
      screen.getByText('RGBA colour (with transparency)', {
        selector: '.badge',
      }),
    ).toBeInTheDocument();
    expect(screen.getByText(/not a calibrated measurement/)).toBeInTheDocument();
  });

  it('drops an answer that is not the latest one', async () => {
    const pending: ((response: Response) => void)[] = [];
    const h = harness({
      debounceMs: 30,
      preview: (_body, call) => (call === 1 ? new Promise<Response>((resolve) => pending.push(resolve)) : pictureResponse(777)),
    });
    const { user } = await open(h);
    await chooseRecipe(user);
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    typeInto('Opacity of the top (%)', '20');
    await waitFor(() => {
      expect(h.previews().length).toBe(2);
    });
    await waitFor(() => {
      expect(screen.getByText(/Preview 777 × 777 px/)).toBeInTheDocument();
    });
    await act(async () => {
      pending[0]?.(pictureResponse(111));
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(screen.getByText(/Preview 777 × 777 px/)).toBeInTheDocument();
    expect(screen.queryByText(/Preview 111 × 111 px/)).not.toBeInTheDocument();
  });

  it('makes one request for changes that follow each other, after the pause', async () => {
    const h = harness({ debounceMs: 40 });
    const { user } = await open(h);
    await chooseRecipe(user);
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    typeInto('Opacity of the top (%)', '10');
    typeInto('Opacity of the top (%)', '20');
    typeInto('Opacity of the top (%)', '30');
    await waitFor(() => {
      expect(h.previews().length).toBe(2);
    });
    await settle();
    expect(h.previews().length).toBe(2);
    expect(lastPreview(h).recipe.mode).toEqual({
      type: 'blend',
      opacity: 3000,
    });
  });

  it('waits out a busy server after its Retry-After and then shows the picture', async () => {
    const h = harness({
      busyDelayMs: 400,
      preview: (_body, call) => (call === 1 ? failure('image.enhancement_busy', 429, [], { 'Retry-After': '1' }) : pictureResponse()),
    });
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(await screen.findByText('The server is busy')).toBeInTheDocument();
    expect(screen.getByText('The enhancement queue is full. The preview is asked for again in 1 s.')).toBeInTheDocument();
    expect(await screen.findByRole('img', { name: /Preview of the composite/ })).toBeInTheDocument();
    expect(h.previews().length).toBe(2);
    expect(screen.queryByText('The server is busy')).not.toBeInTheDocument();
  });

  it('shows a day/night merge of an image with no navigation as a state of its own, not as a failure of the server', async () => {
    const h = harness({
      preview: () => failure('image.enhancement_unavailable', 422, [], {}),
    });
    const { user } = await open(h);
    await chooseRecipe(user, NIGHT.title);
    const state = (
      await screen.findByText('Not available for this image', {
        selector: '.alert-title',
      })
    ).closest('.alert');
    if (!(state instanceof HTMLElement)) throw new Error('state');
    expect(within(state).getByText(/A day\/night merge needs the navigation of the image, and this image has none/)).toBeInTheDocument();
    expect(within(state).getByText('Server: The server sentence.')).toBeInTheDocument();
    expect(state).toHaveAttribute('role', 'status');
    expect(screen.queryByText('The data could not be loaded')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
    // The recipe is not wrong: nothing is marked.
    expect(document.querySelector('.field-error')).toBeNull();
  });

  it('shows any other failure of the server with a way to ask again', async () => {
    let fail = true;
    const h = harness({
      preview: () => (fail ? failure('image.enhancement_failed', 500) : pictureResponse()),
    });
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(await screen.findByText('The data could not be loaded')).toBeInTheDocument();
    fail = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('img', { name: /Preview of the composite/ })).toBeInTheDocument();
  });

  it('marks the slot the server refuses, and says the images cannot be combined', async () => {
    const h = harness({
      preview: () =>
        failure('image.composition_mismatch', 409, [
          {
            field: 'sources.top',
            code: 'time_apart',
            message: 'The top source is too far in time.',
          },
        ]),
    });
    const { user } = await open(h);
    await chooseRecipe(user);
    await screen.findByText('These images cannot be combined. See the marked sources.');
    expect(within(slot('top')).getByRole('alert')).toHaveTextContent(
      'Refused: The scan time is more than 60 s from another source, so it is not the same scan.',
    );
    expect(within(slot('base.red')).queryByRole('alert')).not.toBeInTheDocument();
  });

  it('says the renditions have different sizes, whichever slot is the cause', async () => {
    const h = harness({
      preview: () =>
        failure('image.composition_mismatch', 409, [
          {
            field: 'sources.all',
            code: 'shape_different',
            message: 'The renditions do not have the same size.',
          },
        ]),
    });
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(
      await screen.findByText('The file does not have the proportions of the largest source, so it cannot be brought to the same grid.'),
    ).toBeInTheDocument();
  });

  it('marks the control of the mode the server refuses', async () => {
    const h = harness({
      preview: () =>
        failure('image.invalid_recipe', 400, [
          {
            field: 'mode.opacity',
            code: 'parameter',
            message: 'the opacity is 0 to 10 000 (hundredths of a percent)',
          },
        ]),
    });
    const { user } = await open(h);
    await chooseRecipe(user);
    await screen.findByText('The server did not accept the recipe. See the marked values.');
    const field = screen.getByLabelText('Opacity of the top (%)');
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('This value is outside what the mode accepts.')).toBeInTheDocument();
  });

  it('says a layer on transparency needs a top that has some, on the control that chooses the key', async () => {
    const h = harness({
      preview: () =>
        failure('image.invalid_recipe', 400, [
          {
            field: 'mode.key',
            code: 'step',
            message: 'The top rendition has no transparency: use a colour key, or a gradient with transparent stops.',
          },
        ]),
    });
    const { user } = await open(h);
    await chooseRecipe(user, LAYER.title);
    const key = await screen.findByLabelText('What counts as empty in the top');
    await waitFor(() => {
      expect(key).toHaveAttribute('aria-invalid', 'true');
    });
    expect(
      screen.getByText('The top has no transparency, so there is nothing to key on. Use a colour key or choose another recipe.'),
    ).toBeInTheDocument();
  });

  it('marks both twilight controls the server refuses, and any other member of the mode', async () => {
    const h = harness({
      preview: () =>
        failure('image.invalid_recipe', 400, [
          {
            field: 'mode.twilightLow',
            code: 'parameter',
            message: 'the elevation is -18.0 to 90.0 degrees (tenths of a degree)',
          },
          {
            field: 'mode',
            code: 'invalid_combination',
            message: 'the lower elevation of the twilight must be below the upper one',
          },
          {
            field: 'mode.sun',
            code: 'unknown_member',
            message: 'the member does not belong to this mode',
          },
        ]),
    });
    const { user } = await open(h);
    await chooseRecipe(user, NIGHT.title);
    await screen.findByText('The server did not accept the recipe. See the marked values.');
    expect(screen.getByLabelText('Twilight lower limit: sun elevation (°)')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('Twilight upper limit: sun elevation (°)')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('The lower limit of the twilight must be below the upper limit.')).toBeInTheDocument();
    expect(screen.getByText('The recipe has a member this server does not know.')).toBeInTheDocument();
  });

  it('shows what the server refuses inside a rendition, which this screen does not edit, with the sentence of the server', async () => {
    const h = harness({
      preview: () =>
        failure('image.invalid_recipe', 400, [
          {
            field: 'top.chain[0]',
            code: 'brand_new',
            message: 'A rule of a later server.',
          },
        ]),
    });
    const { user } = await open(h);
    await chooseRecipe(user);
    expect(await screen.findByText('A rule of a later server.')).toBeInTheDocument();
  });
});

describe('storing the composite', () => {
  async function ready(h: ReturnType<typeof harness>, title = BLEND.title) {
    const opened = await open(h);
    await chooseRecipe(opened.user, title);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save composite' })).toBeEnabled();
    });
    return opened;
  }

  it('sends the recipe with the edited mode and the file of each slot, and says it was stored with its sources and a link to it', async () => {
    const h = harness();
    const { user } = await ready(h);
    typeInto('Opacity of the top (%)', '20');
    await user.click(screen.getByRole('button', { name: 'Save composite' }));
    await settle();
    expect(h.composite.saveComposite).toHaveBeenCalledTimes(1);
    const [sent, sources] = h.composite.saveComposite.mock.calls[0] ?? [];
    expect(sent).toEqual({
      ...BLEND.recipe,
      mode: { type: 'blend', opacity: 2000 },
    });
    expect(sources).toEqual(SOURCES);
    const done = screen.getByText('Composite stored', { selector: '.alert-title' }).closest('.alert');
    if (!(done instanceof HTMLElement)) throw new Error('alert');
    expect(within(done).getByText('A new derived colour version was stored, linked to its sources.')).toBeInTheDocument();
    expect(within(done).getByText('goes-19_enhanced_20261114T120000Z_derived-composite.png')).toBeInTheDocument();
    expect(within(done).getByText('5,424 × 5,424 px')).toBeInTheDocument();
    expect(within(done).getByText('RGB colour')).toBeInTheDocument();
    expect(
      within(done)
        .getAllByRole('listitem')
        .map((entry) => entry.textContent),
    ).toEqual(['Base · Red · Channel 2', 'Base · Green · Channel 13', 'Base · Blue · Channel 13', 'Top · Channel 15']);
    expect(within(done).getByRole('link', { name: 'Open in viewer' })).toHaveAttribute(
      'href',
      `/image-viewer?page=2&size=24&product=${COMPOSITE_ID}`,
    );
    expect(within(done).getByRole('link', { name: 'Download' })).toHaveAttribute('href', expect.stringContaining(COMPOSITE_ID));
    expect(within(done).getByRole('link', { name: 'Show them in the gallery' })).toBeInTheDocument();
  });

  it('reads the list of saved versions again after a save', async () => {
    const h = harness();
    const { user } = await ready(h);
    const before = h.getEnhancements.mock.calls.length;
    await user.click(screen.getByRole('button', { name: 'Save composite' }));
    await settle();
    expect(h.getEnhancements.mock.calls.length).toBeGreaterThan(before);
  });

  it('says a composite that was stored before is not written again, and shows an RGBA one as such', async () => {
    const h = harness({
      save: () => Promise.resolve(savedComposite(false, { channels: 4 })),
    });
    const { user } = await ready(h);
    await user.click(screen.getByRole('button', { name: 'Save composite' }));
    await settle();
    const done = screen.getByText('Already stored', { selector: '.alert-title' }).closest('.alert');
    if (!(done instanceof HTMLElement)) throw new Error('alert');
    expect(within(done).getByText(/nothing was written again/)).toBeInTheDocument();
    expect(within(done).getByText('RGBA colour (with transparency)')).toBeInTheDocument();
    expect(screen.queryByText('Composite stored')).not.toBeInTheDocument();
  });

  it('is disabled while it is stored, and clears the message when the mode changes', async () => {
    let finish: (value: SavedComposite) => void = () => undefined;
    const h = harness({
      save: () => new Promise<SavedComposite>((resolve) => (finish = resolve)),
    });
    const { user } = await ready(h);
    await user.click(screen.getByRole('button', { name: 'Save composite' }));
    expect(screen.getByRole('button', { name: 'Save composite' })).toBeDisabled();
    expect(screen.getByText('Saving…')).toBeInTheDocument();
    await act(async () => {
      finish(savedComposite());
      await Promise.resolve();
    });
    await settle();
    expect(screen.getByText('Composite stored')).toBeInTheDocument();
    typeInto('Opacity of the top (%)', '30');
    expect(screen.queryByText('Composite stored')).not.toBeInTheDocument();
  });

  it('shows what the server refuses on the control or the slot, and the unavailable day/night merge as such', async () => {
    const { ApiClientError } = await import('../../api/errors');
    const refuse = (code: string, status: number, fields: { field: string; code: string; message: string }[] = []) =>
      Promise.reject(
        new ApiClientError({
          kind: 'api',
          code,
          message: 'The server sentence.',
          status,
          errorClass: 'conflict',
          fields,
        }),
      );
    const invalid = harness({
      save: () => refuse('image.invalid_recipe', 400, [{ field: 'mode.opacity', code: 'parameter', message: 'm' }]),
    });
    const first = await ready(invalid);
    await first.user.click(screen.getByRole('button', { name: 'Save composite' }));
    await settle();
    expect(screen.getAllByText('The server did not accept the recipe. See the marked values.').length).toBeGreaterThan(0);
    expect(screen.getByLabelText('Opacity of the top (%)')).toHaveAttribute('aria-invalid', 'true');
    first.unmount();

    const changed = harness({
      save: () => refuse('image.composition_mismatch', 409, [{ field: 'sources.base.green', code: 'source_changed', message: 'm' }]),
    });
    const second = await ready(changed);
    await second.user.click(screen.getByRole('button', { name: 'Save composite' }));
    await settle();
    expect(within(slot('base.green')).getByRole('alert')).toHaveTextContent(
      'Refused: The file changed since it was chosen. Choose the sources again.',
    );
    second.unmount();

    const night = harness({
      save: () => refuse('image.enhancement_unavailable', 422),
    });
    const third = await ready(night, NIGHT.title);
    await third.user.click(screen.getByRole('button', { name: 'Save composite' }));
    await settle();
    expect(
      screen.getAllByText('Not available for this image', {
        selector: '.alert-title',
      }).length,
    ).toBeGreaterThan(0);
    expect(screen.queryByText('The data could not be loaded')).not.toBeInTheDocument();
    third.unmount();

    const full = harness({
      save: () => refuse('image.too_many_versions', 429),
    });
    const fourth = await ready(full);
    await fourth.user.click(screen.getByRole('button', { name: 'Save composite' }));
    await settle();
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('the saved versions', () => {
  it('list a composite with its slots as parents, and say it is a composite', async () => {
    const h = harness({ versions: [compositeVersion()] });
    await open(h, undefined, false);
    const card = document.querySelector<HTMLElement>(`[data-version="${COMPOSITE_ID}"]`);
    if (card === null) throw new Error('no card');
    expect(within(card).getByText('Composite', { selector: '.badge' })).toBeInTheDocument();
    expect(within(card).getByText('Recipe: False colour + IR cold tops (blend)')).toBeInTheDocument();
    const parents = within(card).getByRole('list', { name: 'Sources' });
    expect(
      within(parents)
        .getAllByRole('listitem')
        .map((entry) => entry.textContent),
    ).toEqual([
      'Base · Red: Channel 2 Open the Base · Red source in the viewer',
      'Base · Green: Channel 13 Open the Base · Green source in the viewer',
      'Base · Blue: Channel 13 Open the Base · Blue source in the viewer',
      'Top: Channel 15 Open the Top source in the viewer',
    ]);
    expect(
      within(parents).getByRole('link', {
        name: 'Open the Top source in the viewer',
      }),
    ).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${SOURCE_IDS['15']}`);
    // A composite is not loaded back into an editor.
    expect(within(card).queryByRole('button', { name: 'Load recipe into editor' })).not.toBeInTheDocument();
    expect(within(card).queryByRole('button', { name: 'Load chain into editor' })).not.toBeInTheDocument();
  });

  it('show a parent that is gone from the index as removed, and a composite whose recipe is not recorded', async () => {
    const h = harness({
      versions: [
        compositeVersion({
          recipe: undefined,
          parents: [
            {
              slot: 'base',
              id: SOURCE_IDS['2'],
              channel: '2',
              available: false,
            },
            {
              slot: 'top',
              id: SOURCE_IDS['15'],
              channel: '15',
              available: true,
            },
          ],
        }),
      ],
    });
    await open(h, undefined, false);
    expect(screen.getByText('The recipe of this composition is not recorded.')).toBeInTheDocument();
    expect(screen.getByText('Removed', { selector: '.badge' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the Top source in the viewer' })).toBeInTheDocument();
  });
});

describe('in Brazilian Portuguese', () => {
  it('is translated: the mode, the recipe, its note, the slots, the reasons, the mode controls and the save', async () => {
    const h = harness({ versions: [compositeVersion()] });
    const { user } = await open(h, 'pt-BR');
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual(['Cadeia de operações', 'Composto']);
    await user.selectOptions(screen.getByLabelText('Receita'), 'Cor falsa + topos frios do IV (mesclagem)');
    await settle();
    await settle();
    expect(
      screen.getByText('Aprimoramento visual, não é um produto calibrado', {
        selector: '.alert-title',
      }),
    ).toBeInTheDocument();
    expect(screen.getByText(/^Aprimoramento visual, não é um produto calibrado\. A cor falsa \(canais 2 e 13\)/)).toBeInTheDocument();
    expect(screen.getByText('Precisa dos canais 2, 13, 15.')).toBeInTheDocument();
    expect(
      within(slot('base.red')).getByRole('heading', {
        name: 'Base · Vermelho · Canal 2',
      }),
    ).toBeInTheDocument();
    expect(within(slot('top')).getByRole('heading', { name: 'Topo · Canal 15' })).toBeInTheDocument();
    expect(within(slot('top')).getByText('Encontrada')).toBeInTheDocument();
    expect(screen.getByLabelText('Opacidade do topo (%)')).toHaveValue('55,00');
    await user.selectOptions(screen.getByLabelText('Receita'), 'Cor falsa de dia / IV de noite');
    await settle();
    expect(screen.getByLabelText('Limite inferior do crepúsculo: elevação do sol (°)')).toHaveValue('0,0');
    expect(screen.getByText(/A elevação do sol de cada pixel é calculada a partir da navegação da imagem/)).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Guardar composto' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Guardar composto' }));
    await settle();
    const done = screen.getByText('Composto guardado', { selector: '.alert-title' }).closest('.alert');
    if (!(done instanceof HTMLElement)) throw new Error('alert');
    expect(within(done).getByText('Base · Vermelho · Canal 2')).toBeInTheDocument();
    const card = document.querySelector<HTMLElement>(`[data-version="${COMPOSITE_ID}"]`);
    expect(card).not.toBeNull();
    expect(within(card as HTMLElement).getByText('Composto', { selector: '.badge' })).toBeInTheDocument();
    expect(
      within(card as HTMLElement).getByRole('link', {
        name: 'Abrir a fonte Topo no visualizador',
      }),
    ).toBeInTheDocument();
  });

  it('shows the unavailable day/night merge and the reasons in Portuguese', async () => {
    const h = harness({
      preview: () => failure('image.enhancement_unavailable', 422),
    });
    const { user } = await open(h, 'pt-BR');
    await user.selectOptions(screen.getByLabelText('Receita'), 'Cor falsa de dia / IV de noite');
    await settle();
    await settle();
    expect(
      await screen.findByText('Indisponível para esta imagem', {
        selector: '.alert-title',
      }),
    ).toBeInTheDocument();
    expect(screen.getByText('Servidor: The server sentence.')).toBeInTheDocument();
  });
});

describe('the accessibility of the composite mode', () => {
  it.each([[undefined], ['pt-BR' as const]])(
    'has no violation with a blend, a layer on a colour and a day/night merge, and a picture shown (%s)',
    async (language) => {
      const h = harness({
        catalog: compositeCatalog({ examples: [BLEND, LAYER, NIGHT, ODD] }),
        versions: [compositeVersion()],
      });
      const { user, container } = await open(h, language);
      const recipe = language === 'pt-BR' ? 'Receita' : 'Recipe';
      await user.selectOptions(screen.getByLabelText(recipe), language === 'pt-BR' ? 'Cor falsa + topos frios do IV (mesclagem)' : BLEND.title);
      await settle();
      await settle();
      await waitFor(() => {
        expect(screen.getAllByRole('img').some((img) => img.getAttribute('alt')?.startsWith(language === 'pt-BR' ? 'Prévia' : 'Preview'))).toBe(true);
      });
      expect(await accessibilityViolations(container)).toEqual([]);
      await user.selectOptions(screen.getByLabelText(recipe), language === 'pt-BR' ? 'Cor falsa + topos frios do IV (camada)' : LAYER.title);
      await settle();
      await user.selectOptions(
        screen.getByLabelText(language === 'pt-BR' ? 'O que conta como vazio no topo' : 'What counts as empty in the top'),
        'colour',
      );
      await settle();
      expect(await accessibilityViolations(container)).toEqual([]);
      await user.selectOptions(screen.getByLabelText(recipe), language === 'pt-BR' ? 'Cor falsa de dia / IV de noite' : NIGHT.title);
      await settle();
      expect(await accessibilityViolations(container)).toEqual([]);
    },
  );

  it('has no violation when slots are missing or refused, a field is marked, or the merge is unavailable', async () => {
    const h = harness({
      catalog: compositeCatalog({ examples: [ODD, NIGHT] }),
      preview: () => failure('image.enhancement_unavailable', 422),
    });
    const { user, container } = await open(h);
    await chooseRecipe(user, 'Odd channels');
    expect(await accessibilityViolations(container)).toEqual([]);
    await chooseRecipe(user, NIGHT.title);
    await screen.findByText('Not available for this image');
    typeInto('Twilight lower limit: sun elevation (°)', '9');
    expect(await accessibilityViolations(container)).toEqual([]);
    for (const name of ['Recipe', 'Twilight lower limit: sun elevation (°)', 'Twilight upper limit: sun elevation (°)']) {
      expect(screen.getByLabelText(name)).toBeInTheDocument();
    }
  });
});

describe('a mode of a recipe that is edited', () => {
  it('is sent as typed for every mode, never changing the other members of the recipe', async () => {
    const modes: CompositeMode[] = [];
    const h = harness({
      preview: (body) => {
        modes.push(body.recipe.mode);
        return pictureResponse();
      },
    });
    const { user } = await open(h);
    await chooseRecipe(user, NIGHT.title);
    typeInto('Twilight upper limit: sun elevation (°)', '10');
    await waitFor(() => {
      expect(modes.at(-1)).toEqual({
        type: 'dayNight',
        twilightLow: 0,
        twilightHigh: 100,
      });
    });
    expect(lastPreview(h).recipe).toEqual({
      ...NIGHT.recipe,
      mode: { type: 'dayNight', twilightLow: 0, twilightHigh: 100 },
    });
  });
});
