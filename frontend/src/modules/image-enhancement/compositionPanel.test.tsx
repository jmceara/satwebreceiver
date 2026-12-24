// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { CompositionCatalog, CompositionServices, Recipe, SavedComposition } from '../../api/composition';
import type { EnhancementVersion, OperationInfo, OperationList } from '../../api/enhancement';
import { ApiClientError } from '../../api/errors';
import type { ProductDetail } from '../../api/types';
import {
  ANCHOR,
  COMPOSITION_ID,
  EXAMPLE,
  SOURCE_IDS,
  catalog,
  compositionVersion,
  recipe,
  resolution,
  savedComposition,
  savedRecipe,
  siblings,
} from '../../test/compositionFixtures';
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

const pct = (name: string, fallback = 0) => ({ name, type: 'integer', min: 0, max: 10_000, default: fallback, scale: 100, unit: '%' }) as const;
const op = (id: string, parameters: OperationInfo['parameters'] = [], channels: OperationInfo['channels'] = 'gray'): OperationInfo => ({
  id,
  version: 1,
  bitDepth: 'preserved',
  channels,
  parameters,
});
const OPERATIONS: OperationList = {
  operations: [
    op('invert'),
    op('crop', [pct('left'), pct('top')]),
    op('levels', [pct('blackPoint'), pct('whitePoint', 10_000)]),
    op('gamma', [{ name: 'gamma', type: 'integer', min: 10, max: 1000, default: 100, scale: 100, unit: '' }]),
    op('colormap', [], 'grayToColor'),
    op('sharpen', [{ name: 'radius', type: 'integer', min: 1, max: 10, default: 2, scale: 1, unit: 'px' }]),
  ],
  maxSteps: 16,
  minPreviewSide: 64,
  maxPreviewSide: 2048,
};

const bodyOf = (init: RequestInit | undefined): string => (typeof init?.body === 'string' ? init.body : '');
const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

function pictureResponse(width = 1024): Response {
  return new Response(PNG, {
    headers: {
      'Content-Type': 'image/png',
      'X-Image-Variant': 'composition-preview',
      'X-Image-Channels': '3',
      'X-Image-Width': String(width),
      'X-Image-Height': String(width),
      'X-Source-Width': '5424',
      'X-Source-Height': '5424',
      'X-Image-Reduced': 'true',
    },
  });
}

function failure(code: string, status: number, fields: { field: string; code: string; message: string }[] = [], headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify({ error: { code, class: 'conflict', message: 'm', requestId: 'req-1', fields } }), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  });
}

interface PreviewBody {
  recipe: Recipe;
  sources: { red: string; green: string; blue: string };
  maxSide: number;
}

interface Options {
  readonly product?: ProductDetail;
  readonly catalog?: CompositionCatalog;
  readonly versions?: EnhancementVersion[];
  readonly composition?: boolean;
  readonly preview?: (body: PreviewBody, call: number) => Promise<Response> | Response;
  readonly resolve?: CompositionServices['resolve'];
  readonly save?: (recipe: Recipe, sources: PreviewBody['sources']) => Promise<SavedComposition>;
  readonly debounceMs?: number;
  readonly busyDelayMs?: number;
}

function harness(options: Options = {}) {
  let call = 0;
  const library = { current: options.catalog ?? catalog() };
  const composition = {
    getCompositions: vi.fn<CompositionServices['getCompositions']>(() => Promise.resolve(library.current)),
    getScanSiblings: vi.fn<CompositionServices['getScanSiblings']>(() => Promise.resolve(siblings())),
    resolve: vi.fn<CompositionServices['resolve']>(
      options.resolve ?? ((subject) => ('recipe' in subject ? Promise.resolve(resolution(subject.recipe)) : Promise.reject(new Error('not used')))),
    ),
    saveComposition: vi.fn<CompositionServices['saveComposition']>((subject, sources) =>
      options.save === undefined ? Promise.resolve(savedComposition()) : options.save(subject, sources),
    ),
    putRecipe: vi.fn<CompositionServices['putRecipe']>((id, subject, replace) => {
      const exists = library.current.recipes.some((saved) => saved.id === id);
      if (exists && !replace) {
        return Promise.reject(new ApiClientError({ kind: 'api', code: 'image.recipe_exists', message: 'm', status: 409, errorClass: 'conflict' }));
      }
      const saved = savedRecipe({ id, name: subject.name, recipe: subject });
      library.current = { ...library.current, recipes: [...library.current.recipes.filter((entry) => entry.id !== id), saved] };
      return Promise.resolve({ created: !exists, recipe: saved });
    }),
    deleteRecipe: vi.fn<CompositionServices['deleteRecipe']>((id) => {
      library.current = { ...library.current, recipes: library.current.recipes.filter((entry) => entry.id !== id) };
      return Promise.resolve(null);
    }),
  };
  const stored = [...(options.versions ?? [])];
  const getEnhancements = vi.fn<EnhancementServices['api']['getEnhancements']>(() => Promise.resolve({ items: [...stored], maxVersions: 100 }));
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = urlOf(input);
    if (url.endsWith('/compositions/preview')) {
      call += 1;
      const body = JSON.parse(bodyOf(init)) as PreviewBody;
      return Promise.resolve((options.preview ?? (() => pictureResponse()))(body, call));
    }
    return Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/png', 'X-Image-Variant': 'display-rendition' } }));
  });
  const services: EnhancementServices = {
    api: {
      getProduct: vi.fn(() => Promise.resolve(options.product ?? product())),
      getImageOperations: () => Promise.resolve(OPERATIONS),
      getEnhancements,
      saveEnhancement: () => Promise.reject(new Error('not used here')),
      getImageTables: () =>
        Promise.resolve({ builtin: [], imported: [], limits: { maxBytes: 65_536, maxStrip: 4096, maxImported: 32, maxTextBytes: 8192, maxName: 64 } }),
      importImageTable: () => Promise.reject(new Error('not used here')),
      deleteImageTable: () => Promise.reject(new Error('not used here')),
    },
    ...(options.composition === false ? {} : { composition }),
    fetcher,
    debounceMs: options.debounceMs ?? 5,
    busyDelayMs: options.busyDelayMs ?? 5,
    retryDelayMs: 0,
  };
  const previews = () =>
    fetcher.mock.calls.filter(([input]) => urlOf(input).endsWith('/compositions/preview')).map(([, init]) => JSON.parse(bodyOf(init)) as PreviewBody);
  return { services, composition, getEnhancements, fetcher, previews, library, stored };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR', inComposition = true) {
  const router = createMemoryRouter(
    [
      { path: '/image-enhancement', element: <ImageEnhancementPage services={h.services} /> },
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
  if (inComposition) {
    await user.click(screen.getByRole('tab', { name: language === 'pt-BR' ? 'Composição RGB' : 'RGB composition' }));
    await settle();
    await settle();
  }
  return { router, user, ...view };
}

async function chooseExample(user: ReturnType<typeof userEvent.setup>, title = 'Infrared 7 / 13 / 15, plain') {
  await user.selectOptions(screen.getByLabelText('Recipe'), title);
  await settle();
  await settle();
}

const role = (name: 'red' | 'green' | 'blue' | 'finish'): HTMLElement => {
  const found = document.querySelector<HTMLElement>(`[data-role="${name}"]`);
  if (found === null) throw new Error(`no section for ${name}`);
  return found;
};

/** A recipe that needs channel 8, which the scan did not receive, and channel 9, which was received incomplete. */
const ODD = recipe({
  name: 'Odd channels',
  roles: { red: { channel: '7' }, green: { channel: '8' }, blue: { channel: '9' } },
  finish: [],
});
const ODD_EXAMPLE = { ...EXAMPLE, id: 'odd-8-9', title: 'Odd channels', requires: ['7', '8', '9'], recipe: ODD };

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
});

afterEach(() => {
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the composition mode of the Image Enhancement screen', () => {
  it('is a second mode beside the operation chain, which stays the first and keeps what was edited', async () => {
    const h = harness();
    const { user } = await open(h, undefined, false);
    const chain = screen.getByRole('tab', { name: 'Operation chain' });
    const composition = screen.getByRole('tab', { name: 'RGB composition' });
    expect(chain).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('heading', { name: 'Chain of operations' })).toBeInTheDocument();
    expect(h.composition.getCompositions).not.toHaveBeenCalled();
    await user.selectOptions(screen.getByLabelText('Operation'), 'Invert');
    await user.click(screen.getByRole('button', { name: 'Add step' }));
    await user.click(composition);
    await settle();
    expect(composition).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('heading', { name: 'Chain of operations' })).not.toBeInTheDocument();
    expect(screen.getByLabelText('Recipe')).toBeInTheDocument();
    await user.click(chain);
    expect(screen.getByRole('heading', { name: /Invert/ })).toBeInTheDocument();
  });

  it('is operable from the keyboard: the arrows move between the modes', async () => {
    const h = harness();
    const { user } = await open(h, undefined, false);
    screen.getByRole('tab', { name: 'Operation chain' }).focus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByRole('tab', { name: 'RGB composition' })).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{ArrowLeft}');
    expect(screen.getByRole('tab', { name: 'Operation chain' })).toHaveAttribute('aria-selected', 'true');
  });

  it('is not offered when the services cannot compose: the screen is the chain editor alone', async () => {
    const h = harness({ composition: false });
    await open(h, undefined, false);
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Chain of operations' })).toBeInTheDocument();
  });

  it('refuses a derived version as the anchor, and says why instead of offering sources that cannot be used', async () => {
    const h = harness({ product: product({ productType: 'enhanced', derivedFrom: 'ee'.repeat(16) }) });
    await open(h);
    expect(screen.getByText('A derived version cannot be a source')).toBeInTheDocument();
    expect(h.composition.getScanSiblings).not.toHaveBeenCalled();
    expect(screen.queryByLabelText('Recipe')).not.toBeInTheDocument();
  });

  it('starts with no channel chosen and asks for nothing: no file is looked for and no picture is made', async () => {
    const h = harness();
    await open(h);
    expect(h.composition.getScanSiblings).toHaveBeenCalledWith(ANCHOR, expect.anything());
    expect(h.composition.resolve).not.toHaveBeenCalled();
    expect(h.previews()).toEqual([]);
    expect(screen.getByText(/Choose a channel for each of red, green and blue, or pick a recipe/)).toBeInTheDocument();
    expect(screen.getAllByText('No channel chosen for this role yet.')).toHaveLength(3);
    expect(screen.getByRole('button', { name: 'Save composition' })).toBeDisabled();
    expect(screen.getByText('Choose a channel for each of red, green and blue.', { selector: '#composition-save-reason' })).toBeInTheDocument();
  });
});

describe('a recipe', () => {
  it('is chosen from the examples, which are labelled as examples and not as calibrated products', async () => {
    const h = harness();
    const { user } = await open(h);
    const select = screen.getByLabelText('Recipe');
    const group = within(select).getByRole('group', { name: 'Examples (not calibrated products)' });
    expect(within(group).getAllByRole('option').map((option) => option.textContent)).toEqual([
      'Infrared 7 / 13 / 15, plain',
      'Visible and infrared, convection style',
    ]);
    await chooseExample(user);
    const note = screen.getByText('Example, not a calibrated product', { selector: '.alert-title' }).closest('.alert');
    if (!(note instanceof HTMLElement)) throw new Error('note');
    expect(within(note).getByText(/Example, not a calibrated product\. Channels 7 \(shortwave window\), 13 and 15/)).toBeInTheDocument();
    expect(within(note).getByText('Needs the channels 7, 13, 15.')).toBeInTheDocument();
    expect(screen.getByLabelText('Name')).toHaveValue('Infrared 7 / 13 / 15, plain');
  });

  it('is loaded with its channels, its steps and its final steps, and the infrared channels are said to be inverted', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    expect(screen.getByLabelText('Channel for Red')).toHaveValue('7');
    expect(screen.getByLabelText('Channel for Green')).toHaveValue('13');
    expect(screen.getByLabelText('Channel for Blue')).toHaveValue('15');
    expect(within(role('red')).getByRole('button', { name: /Adjust Red · 1 step/ })).toBeInTheDocument();
    expect(within(role('green')).getByRole('button', { name: /Adjust Green · 0 steps/ })).toBeInTheDocument();
    expect(within(role('finish')).getByRole('button', { name: /Adjust the final steps · 1 step/ })).toBeInTheDocument();
    expect(within(role('red')).getByText(/The raw counts of an infrared channel are inverted/)).toBeInTheDocument();
  });

  it('shows saved recipes beside the examples, and a custom one needs no recipe at all', async () => {
    const h = harness();
    const { user } = await open(h);
    const select = screen.getByLabelText('Recipe');
    expect(within(within(select).getByRole('group', { name: 'Saved recipes' })).getByRole('option', { name: 'My clouds' })).toBeInTheDocument();
    await user.selectOptions(select, 'My clouds');
    await settle();
    expect(screen.getByLabelText('Channel for Red')).toHaveValue('2');
    expect(screen.getByLabelText('Channel for Blue')).toHaveValue('13');
    expect(screen.getByText(/Saved recipe my-clouds, last written/)).toBeInTheDocument();
    expect(screen.queryByText('Example, not a calibrated product', { selector: '.alert-title' })).not.toBeInTheDocument();
    await user.selectOptions(select, 'Custom (choose the channels and steps below)');
    // A custom recipe keeps what is in the editor.
    expect(screen.getByLabelText('Channel for Red')).toHaveValue('2');
    expect(screen.queryByText(/Saved recipe my-clouds/)).not.toBeInTheDocument();
  });

  it('leaves out the steps of an operation the server does not know and says so', async () => {
    const unknown = { ...EXAMPLE, id: 'new-op', title: 'New operation', recipe: recipe({ finish: [{ id: 'gamma', parameters: { gamma: 120 } }, { id: 'vignette', parameters: {} }] }) };
    const h = harness({ catalog: catalog({ examples: [unknown] }) });
    const { user } = await open(h);
    await chooseExample(user, 'New operation');
    expect(screen.getByText('1 step of that recipe uses an operation this server does not know and was left out.')).toBeInTheDocument();
    expect(within(role('finish')).getByRole('button', { name: /Adjust the final steps · 1 step/ })).toBeInTheDocument();
  });
});

describe('the sources of the roles', () => {
  it('are found through the resolution of the recipe on the scan of the anchor, each with its time offset', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    const [subject, anchor] = h.composition.resolve.mock.calls.at(-1) ?? [];
    expect(anchor).toBe(ANCHOR);
    expect(subject).toEqual({
      recipe: { schema: 1, name: 'scan', roles: { red: { channel: '7' }, green: { channel: '13' }, blue: { channel: '15' } } },
    });
    expect(within(role('red')).getByText('Found')).toBeInTheDocument();
    expect(within(role('red')).getByText(/Scan time Nov 14, 2026, 12:00:00 UTC, \+2 s from this image\./)).toBeInTheDocument();
    expect(within(role('green')).getByText(/, 0 s from this image\./)).toBeInTheDocument();
    expect(within(role('blue')).getByText(/, \+4 s from this image\./)).toBeInTheDocument();
    const openLink = within(role('red')).getByRole('link', { name: 'Open the Red source in the viewer' });
    expect(openLink).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${SOURCE_IDS['7']}`);
    // The visible text is the accessible name (WCAG 2.5.3): a label that differs from it fails the browser audit.
    expect(openLink).toHaveTextContent('Open the Red source in the viewer');
    expect(openLink).not.toHaveAttribute('aria-label');
  });

  it('show a role the scan has no file for, and one it refuses, each with its reason, and nothing is previewed', async () => {
    const h = harness({ catalog: catalog({ examples: [ODD_EXAMPLE] }) });
    const { user } = await open(h);
    await chooseExample(user, 'Odd channels');
    expect(within(role('red')).getByText('Found')).toBeInTheDocument();
    expect(within(role('green')).getByText('Missing')).toBeInTheDocument();
    expect(within(role('green')).getByText('No complete original of channel 8 was received in this scan.')).toBeInTheDocument();
    expect(within(role('blue')).getByText('Refused')).toBeInTheDocument();
    expect(
      within(role('blue')).getByText('The file was received incomplete, so it cannot be a source: the missing part would be black in the picture.'),
    ).toBeInTheDocument();
    // The channel the recipe asks for stays in the control, marked as not received, instead of being replaced by another.
    expect(screen.getByLabelText('Channel for Green')).toHaveValue('8');
    expect(within(screen.getByLabelText('Channel for Green')).getByRole('option', { name: 'Channel 8 · not received in this scan' })).toBeInTheDocument();
    expect(h.previews()).toEqual([]);
    expect(screen.getByText(/The preview starts when the scan gives every role a file/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save composition' })).toBeDisabled();
    expect(screen.getByText('Every role needs a file from the scan. See the roles for what is missing.')).toBeInTheDocument();
  });

  it('show the reason the three files do not belong together, translated from its code', async () => {
    const refused: CompositionServices['resolve'] = (subject) => {
      const base = resolution('recipe' in subject ? subject.recipe : recipe());
      return Promise.resolve({
        ...base,
        complete: false,
        roles: base.roles.map((entry) =>
          entry.role === 'blue'
            ? { role: 'blue', channel: entry.channel, status: 'refused', reason: { code: 'time_apart', message: 'English sentence of the server.' } }
            : entry,
        ),
      });
    };
    const h = harness({ resolve: refused });
    const { user } = await open(h);
    await chooseExample(user);
    expect(within(role('blue')).getByText('The scan time is more than 60 s from another source, so it is not the same scan.')).toBeInTheDocument();
    expect(h.previews()).toEqual([]);
  });

  it('show the sentence of the server for a reason this screen has no text for, never a bare code', async () => {
    const odd: CompositionServices['resolve'] = (subject) => {
      const base = resolution('recipe' in subject ? subject.recipe : recipe());
      return Promise.resolve({
        ...base,
        complete: false,
        roles: base.roles.map((entry) =>
          entry.role === 'green' ? { role: 'green', channel: entry.channel, status: 'refused', reason: { code: 'brand_new', message: 'A reason of a later server.' } } : entry,
        ),
      });
    };
    const h = harness({ resolve: odd });
    const { user } = await open(h);
    await chooseExample(user);
    expect(within(role('green')).getByText('A reason of a later server.')).toBeInTheDocument();
  });

  it('are picked by hand from the originals of the scan, and a file that cannot be a source is listed with its reason and cannot be chosen', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    const green = screen.getByLabelText('Channel for Green');
    const options = within(green).getAllByRole('option');
    expect(options.map((option) => option.getAttribute('value'))).toEqual(['', '2', '7', '9', '13', '15']);
    const unusable = within(green).getByRole('option', { name: /Channel 9 .*The file was received incomplete/ });
    expect(unusable).toBeDisabled();
    expect(within(green).getByRole('option', { name: /Channel 13 .*this image/ })).toBeEnabled();
    await user.selectOptions(green, '2');
    await settle();
    await settle();
    const channels = h.composition.resolve.mock.calls.at(-1)?.[0];
    expect(channels).toMatchObject({ recipe: { roles: { red: { channel: '7' }, green: { channel: '2' }, blue: { channel: '15' } } } });
    await waitFor(() => {
      expect(h.previews().at(-1)?.sources).toEqual({ red: SOURCE_IDS['7'], green: SOURCE_IDS['2'], blue: SOURCE_IDS['15'] });
    });
  });

  it('offers an incomplete file whose missing parts are known, and says they stay marked', async () => {
    const known = siblings();
    const items = known.items.map((item) =>
      item.channel === '9' ? { ...item, usable: true, coverageKnown: true, reason: null } : item,
    );
    const h = harness();
    h.composition.getScanSiblings.mockImplementation(() => Promise.resolve({ ...known, items }));
    const { user } = await open(h);
    await chooseExample(user);
    const green = screen.getByLabelText('Channel for Green');
    const option = within(green).getByRole('option', { name: /Channel 9 .*incomplete: its missing parts stay marked in the result/ });
    expect(option).toBeEnabled();
  });

  it('are looked for again only when a channel changes, not when a step does', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    const before = h.composition.resolve.mock.calls.length;
    await user.click(within(role('finish')).getByRole('button', { name: /Adjust the final steps/ }));
    await user.selectOptions(screen.getByLabelText('Operation for the final steps'), 'Invert');
    await user.click(screen.getByRole('button', { name: 'Add step to the final steps' }));
    await settle();
    expect(h.composition.resolve.mock.calls.length).toBe(before);
  });

  it('say so when the image has no sibling in its scan', async () => {
    const h = harness();
    h.composition.getScanSiblings.mockResolvedValue({ anchor: (await h.composition.getScanSiblings(ANCHOR)).anchor, toleranceSeconds: 60, items: [] });
    await open(h);
    expect(screen.getByText(/No other original of this scan is known/)).toBeInTheDocument();
  });

  it('show the failure of the scan lookup with a retry instead of an empty list', async () => {
    const h = harness();
    h.composition.getScanSiblings.mockRejectedValueOnce(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'm', status: null }));
    const { user } = await open(h);
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(screen.getByLabelText('Channel for Red')).toBeInTheDocument();
  });
});

describe('the steps of a composition', () => {
  it('offer a role only the operations that map each value by itself, and the final steps the geometry as well, never a colour operation', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    await user.click(within(role('red')).getByRole('button', { name: /Adjust Red/ }));
    const red = within(role('red')).getByLabelText('Operation for Red');
    expect(within(red).getAllByRole('option').map((option) => option.textContent)).toEqual(['Invert', 'Levels', 'Gamma']);
    await user.click(within(role('finish')).getByRole('button', { name: /Adjust the final steps/ }));
    const finish = screen.getByLabelText('Operation for the final steps');
    expect(within(finish).getAllByRole('option').map((option) => option.textContent)).toEqual(['Invert', 'Crop', 'Levels', 'Gamma']);
  });

  it('are edited with the forms of the operations, and the preview follows with the recipe the editor holds', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(h.previews().length).toBeGreaterThan(0);
    });
    await user.click(within(role('green')).getByRole('button', { name: /Adjust Green/ }));
    await user.selectOptions(within(role('green')).getByLabelText('Operation for Green'), 'Gamma');
    await user.click(within(role('green')).getByRole('button', { name: 'Add step to Green' }));
    await waitFor(() => {
      expect(h.previews().at(-1)?.recipe.roles.green.chain).toEqual([{ id: 'gamma', version: 1, parameters: { gamma: 100 } }]);
    });
    const last = h.previews().at(-1);
    expect(last?.recipe.roles.red).toEqual({ channel: '7', chain: [{ id: 'invert', version: 1, parameters: {} }] });
    expect(last?.recipe.finish).toEqual([{ id: 'gamma', version: 1, parameters: { gamma: 120 } }]);
    expect(last?.sources).toEqual({ red: SOURCE_IDS['7'], green: SOURCE_IDS['13'], blue: SOURCE_IDS['15'] });
    expect(last?.maxSide).toBe(1024);
  });

  it('pause the preview while a value is not valid, with the last picture kept and nothing asked for', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(screen.getAllByRole('img').some((img) => img.getAttribute('alt')?.startsWith('Preview of the RGB composition'))).toBe(true);
    });
    await user.click(within(role('finish')).getByRole('button', { name: /Adjust the final steps/ }));
    const box = within(role('finish')).getByRole('textbox', { name: /Gamma/ });
    await user.clear(box);
    await user.type(box, '99');
    expect(await screen.findByText(/A value is not valid yet, so the preview is not updated/)).toBeInTheDocument();
    // A request that left before the value became invalid is counted already (it is made after the debounce, and the
    // invalid state cancels the pending one): count from here, never from before the typing, on a saturated machine
    // the request of the example may still be on its way when the typing starts.
    const before = h.previews().length;
    await settle();
    expect(h.previews().length).toBe(before);
    expect(screen.getAllByRole('img').some((img) => img.getAttribute('alt')?.startsWith('Preview of the RGB composition'))).toBe(true);
    expect(screen.getByRole('button', { name: 'Save composition' })).toBeDisabled();
  });
});

describe('the preview of a composition', () => {
  it('shows the three roles by channel and what the picture is: a reduced 8-bit colour picture', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    const picture = await screen.findByRole('img', { name: /Preview of the RGB composition/ });
    expect(picture.getAttribute('alt')).toBe('Preview of the RGB composition. Red: Channel 7, Green: Channel 13, Blue: Channel 15');
    expect(screen.getByText('RGB colour', { selector: '.badge' })).toBeInTheDocument();
    const legend = screen.getByRole('list', { name: 'Channels of the roles' });
    expect(within(legend).getAllByRole('listitem').map((item) => item.textContent)).toEqual(['Red: Channel 7', 'Green: Channel 13', 'Blue: Channel 15']);
    expect(screen.getByText(/Preview 1,024 × 1,024 px of an image of 5,424 × 5,424 px\./)).toBeInTheDocument();
    expect(screen.getByText(/The stored composition is made from the full-size originals/)).toBeInTheDocument();
  });

  it('waits after the last change, asks once, and ignores an answer that arrives after a newer request', async () => {
    const pending: ((response: Response) => void)[] = [];
    const h = harness({
      debounceMs: 30,
      preview: (_body, call) => (call === 1 ? new Promise<Response>((resolve) => pending.push(resolve)) : pictureResponse(777)),
    });
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(h.previews().length).toBe(1);
    });
    // Two changes in a row make one request after the pause; the first request is still in flight and is then superseded.
    await user.click(within(role('finish')).getByRole('button', { name: /Adjust the final steps/ }));
    await user.selectOptions(screen.getByLabelText('Operation for the final steps'), 'Invert');
    const add = screen.getByRole('button', { name: 'Add step to the final steps' });
    fireEvent.click(add);
    fireEvent.click(add);
    await waitFor(() => {
      expect(h.previews().length).toBe(2);
    });
    await settle();
    expect(h.previews()[1]?.recipe.finish).toHaveLength(3);
    await waitFor(() => {
      expect(screen.getByText(/Preview 777 × 777 px/)).toBeInTheDocument();
    });
    // The slow first answer comes in now, and is not shown.
    await act(async () => {
      pending[0]?.(pictureResponse(111));
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(screen.getByText(/Preview 777 × 777 px/)).toBeInTheDocument();
    expect(screen.queryByText(/Preview 111 × 111 px/)).not.toBeInTheDocument();
  });

  it('waits out a busy server after its Retry-After and then shows the picture', async () => {
    const h = harness({
      busyDelayMs: 400,
      preview: (_body, call) => (call === 1 ? failure('image.enhancement_busy', 429, [], { 'Retry-After': '1' }) : pictureResponse()),
    });
    const { user } = await open(h);
    await chooseExample(user);
    expect(await screen.findByText('The server is busy')).toBeInTheDocument();
    expect(screen.getByText('The enhancement queue is full. The preview is asked for again in 1 s.')).toBeInTheDocument();
    expect(await screen.findByRole('img', { name: /Preview of the RGB composition/ })).toBeInTheDocument();
    expect(h.previews().length).toBe(2);
    expect(screen.queryByText('The server is busy')).not.toBeInTheDocument();
  });

  it('marks the role the server refuses, and says the images cannot be composed', async () => {
    const h = harness({
      preview: () =>
        failure('image.composition_mismatch', 409, [{ field: 'sources.blue', code: 'time_apart', message: 'The blue source is too far in time.' }]),
    });
    const { user } = await open(h);
    await chooseExample(user);
    await screen.findByText('These images cannot be composed. See the marked roles.');
    const marked = within(role('blue')).getByRole('alert');
    expect(marked).toHaveTextContent('Refused: The scan time is more than 60 s from another source, so it is not the same scan.');
    expect(within(role('red')).queryByRole('alert')).not.toBeInTheDocument();
  });

  it('marks the step the server refuses, in the role chain it belongs to, opened for the purpose', async () => {
    const h = harness({
      preview: () =>
        failure('image.invalid_recipe', 400, [
          { field: 'roles.red.chain[0]', code: 'unknown_operation', message: 'No operation has this identifier.' },
          { field: 'finish[0].parameters.gamma', code: 'parameter', message: 'The value is outside what the parameter accepts.' },
        ]),
    });
    const { user } = await open(h);
    await chooseExample(user);
    await screen.findByText('The server did not accept the recipe. See the marked roles and steps.');
    expect(within(role('red')).getByText('The server does not know this operation.')).toBeInTheDocument();
    expect(within(role('finish')).getByText('The value is outside what this parameter accepts.')).toBeInTheDocument();
    expect(within(role('green')).queryByText('The server does not know this operation.')).not.toBeInTheDocument();
  });

  it('shows another failure with its own message and a retry that asks again', async () => {
    const h = harness({ preview: (_body, call) => (call === 1 ? failure('image.enhancement_unavailable', 422) : pictureResponse()) });
    const { user } = await open(h);
    await chooseExample(user);
    expect(await screen.findByText('This image cannot be enhanced.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('img', { name: /Preview of the RGB composition/ })).toBeInTheDocument();
  });
});

describe('saving a composition', () => {
  it('stores the recipe on the three files of the scan and links the new version, its parents and the gallery', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    const save = screen.getByRole('button', { name: 'Save composition' });
    await waitFor(() => {
      expect(save).toBeEnabled();
    });
    await user.click(save);
    await settle();
    expect(h.composition.saveComposition).toHaveBeenCalledTimes(1);
    const [subject, sources] = h.composition.saveComposition.mock.calls[0] ?? [];
    expect(sources).toEqual({ red: SOURCE_IDS['7'], green: SOURCE_IDS['13'], blue: SOURCE_IDS['15'] });
    expect(subject?.name).toBe('Infrared 7 / 13 / 15, plain');
    expect(subject?.roles.red.chain).toEqual([{ id: 'invert', version: 1, parameters: {} }]);
    const done = screen.getByText('Composition stored', { selector: '.alert-title' }).closest('.alert');
    if (!(done instanceof HTMLElement)) throw new Error('alert');
    expect(within(done).getByText('A new derived colour version was stored, linked to its three sources.')).toBeInTheDocument();
    expect(within(done).getByText('RGB colour')).toBeInTheDocument();
    expect(within(done).getByText('Red: Channel 7')).toBeInTheDocument();
    expect(within(done).getByText('Blue: Channel 15')).toBeInTheDocument();
    expect(within(done).getAllByText(/5,424 × 5,424 px/, { selector: 'dd' })).toHaveLength(2);
    expect(within(done).getByRole('link', { name: 'Open in viewer' })).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${COMPOSITION_ID}`);
    expect(within(done).getByRole('link', { name: 'Show them in the gallery' })).toHaveAttribute('href', '/image-gallery?type=enhanced');
    expect(h.getEnhancements.mock.calls.length).toBeGreaterThan(1);
  });

  it('says it was already stored when the server did not write it again', async () => {
    const h = harness({ save: () => Promise.resolve(savedComposition(false)) });
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save composition' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Save composition' }));
    await settle();
    expect(screen.getByText('Already stored', { selector: '.alert-title' })).toBeInTheDocument();
    expect(screen.getByText('This recipe on these files had already been stored; nothing was written again.')).toBeInTheDocument();
  });

  it('names an unnamed composition with a fallback instead of asking the server to accept an empty name', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    await user.clear(screen.getByLabelText('Name'));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save composition' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Save composition' }));
    await settle();
    expect(h.composition.saveComposition.mock.calls[0]?.[0].name).toBe('Custom composition');
  });

  it('marks an invalid recipe on the role and the step the server names, and keeps the editor as it is', async () => {
    const h = harness({
      save: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.invalid_recipe',
            message: 'm',
            status: 400,
            fields: [
              { field: 'roles.red.chain[0]', code: 'step', message: 'The step leaves no image.' },
              { field: 'roles.green.channel', code: 'channel', message: 'bad channel' },
              { field: 'finish[0].parameters.gamma', code: 'parameter', message: 'The value is outside what the parameter accepts.' },
            ],
          }),
        ),
    });
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save composition' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Save composition' }));
    await settle();
    expect(screen.getByText('The server did not accept the recipe. See the marked roles and steps.')).toBeInTheDocument();
    expect(within(role('red')).getByText('This step would leave no image.')).toBeInTheDocument();
    expect(within(role('green')).getByText('The channel is not valid: use letters, digits, _ and -.')).toBeInTheDocument();
    expect(within(role('finish')).getByText('The value is outside what this parameter accepts.')).toBeInTheDocument();
    expect(screen.getByLabelText('Channel for Green')).toHaveValue('13');
    // A change clears the marks.
    await user.selectOptions(screen.getByLabelText('Channel for Green'), '2');
    await settle();
    expect(screen.queryByText('The server did not accept the recipe. See the marked roles and steps.')).not.toBeInTheDocument();
  });

  it.each([
    ['time_apart', 'The scan time is more than 60 s from another source, so it is not the same scan.'],
    ['source_changed', 'The file changed since it was chosen. Choose the sources again.'],
    ['shape_different', 'The file does not have the proportions of the largest source, so it cannot be brought to the same grid.'],
  ])('shows a mismatch (%s) on the role it names, in words', async (code, text) => {
    const h = harness({
      save: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.composition_mismatch',
            message: 'm',
            status: 409,
            fields: [{ field: 'sources.green', code, message: 'English sentence.' }],
          }),
        ),
    });
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save composition' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Save composition' }));
    await settle();
    expect(within(role('green')).getByRole('alert')).toHaveTextContent(`Refused: ${text}`);
    expect(screen.getByText('These images cannot be composed. See the marked roles.')).toBeInTheDocument();
    expect(within(role('red')).queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows another failure with a retry that saves again', async () => {
    const save = vi
      .fn<NonNullable<Options['save']>>()
      .mockRejectedValueOnce(new ApiClientError({ kind: 'api', code: 'image.too_many_versions', message: 'm', status: 429, errorClass: 'resource_limit_exceeded' }))
      .mockResolvedValue(savedComposition());
    const h = harness({ save });
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save composition' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Save composition' }));
    await settle();
    expect(screen.getByText('This image already has the most derived versions it can list.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(save).toHaveBeenCalledTimes(2);
    expect(screen.getByText('Composition stored', { selector: '.alert-title' })).toBeInTheDocument();
  });
});

describe('the library of recipes', () => {
  it('saves the recipe under the identifier its name makes, and offers it among the saved recipes', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    const name = screen.getByLabelText('Name');
    expect(name).toHaveAttribute('maxlength', '60');
    expect(screen.getByLabelText('Description')).toHaveAttribute('maxlength', '200');
    await user.clear(name);
    await user.type(name, 'Brand new');
    expect(screen.getByText('Saved under the identifier brand-new.')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save recipe' })).toBeEnabled();
    });
    const reads = h.composition.getCompositions.mock.calls.length;
    await user.click(screen.getByRole('button', { name: 'Save recipe' }));
    await settle();
    await settle();
    expect(h.composition.putRecipe).toHaveBeenCalledTimes(1);
    const [id, body, replace] = h.composition.putRecipe.mock.calls[0] ?? [];
    expect(id).toBe('brand-new');
    expect(replace).toBe(false);
    expect(body?.name).toBe('Brand new');
    expect(body?.roles.green).toEqual({ channel: '13' });
    expect(screen.getByText('The recipe brand-new was saved.')).toBeInTheDocument();
    expect(h.composition.getCompositions.mock.calls.length).toBeGreaterThan(reads);
    expect(within(screen.getByLabelText('Recipe')).getByRole('option', { name: 'Brand new' })).toBeInTheDocument();
    expect(screen.getByLabelText('Recipe')).toHaveValue('saved:brand-new');
  });

  it('asks before it replaces a recipe that has the identifier, and replaces it only when told to', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    await user.clear(screen.getByLabelText('Name'));
    await user.type(screen.getByLabelText('Name'), 'My clouds');
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save recipe' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Save recipe' }));
    await settle();
    const dialog = await screen.findByRole('dialog', { name: 'Replace the recipe?' });
    expect(within(dialog).getByText('A recipe with the identifier my-clouds is already saved. Replace it with this one?')).toBeInTheDocument();
    expect(h.composition.putRecipe).toHaveBeenCalledTimes(1);
    // Cancelling leaves it as it was.
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await settle();
    expect(h.composition.putRecipe).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save recipe' }));
    await settle();
    await user.click(within(await screen.findByRole('dialog', { name: 'Replace the recipe?' })).getByRole('button', { name: 'Replace' }));
    await settle();
    await settle();
    expect(h.composition.putRecipe).toHaveBeenCalledTimes(3);
    expect(h.composition.putRecipe.mock.calls[2]?.[2]).toBe(true);
    expect(screen.getByText('The recipe my-clouds was replaced.')).toBeInTheDocument();
  });

  it('deletes a saved recipe after a confirmation, and goes back to a custom recipe', async () => {
    const h = harness();
    const { user } = await open(h);
    await user.selectOptions(screen.getByLabelText('Recipe'), 'My clouds');
    await settle();
    await user.click(screen.getByRole('button', { name: 'Delete the recipe My clouds' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete this recipe?' });
    expect(h.composition.deleteRecipe).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await settle();
    await settle();
    expect(h.composition.deleteRecipe).toHaveBeenCalledWith('my-clouds');
    expect(screen.getByText(/The recipe My clouds was deleted\. Compositions already stored keep their own copy/)).toBeInTheDocument();
    expect(screen.getByLabelText('Recipe')).toHaveValue('custom');
    expect(within(screen.getByLabelText('Recipe')).queryByRole('option', { name: 'My clouds' })).not.toBeInTheDocument();
    // The channels are not lost: they stay in the editor.
    expect(screen.getByLabelText('Channel for Red')).toHaveValue('2');
  });

  it('shows why a recipe cannot be saved: no name, an identifier of a built-in example, a library that is full', async () => {
    const h = harness({ catalog: catalog({ limits: { ...catalog().limits, maxRecipes: 1 } }) });
    const { user } = await open(h);
    await chooseExample(user);
    const save = screen.getByRole('button', { name: 'Save recipe' });
    // The names are set in one change each: the test is about the checks, and typing them key by key re-rendered the
    // panel some forty times, past the time limit of a loaded full run.
    const name = (value: string) => {
      fireEvent.change(screen.getByLabelText('Name'), { target: { value } });
    };
    name('');
    expect(save).toBeDisabled();
    expect(screen.getByText('Give the recipe a name to save it.')).toBeInTheDocument();
    name('???');
    expect(screen.getByText('The name needs at least one letter or digit to make an identifier.')).toBeInTheDocument();
    name('IR plain 7 13 15');
    expect(screen.getByText('The identifier ir-plain-7-13-15 belongs to a built-in example. Choose another name.')).toBeInTheDocument();
    name('Another');
    expect(save).toBeDisabled();
    expect(screen.getByText('The library already holds the most recipes it can (1). Delete one first.')).toBeInTheDocument();
    expect(screen.getByText('1 of 1 recipes saved.')).toBeInTheDocument();
    // A recipe already saved can still be replaced when the library is full.
    name('My clouds');
    await waitFor(() => {
      expect(save).toBeEnabled();
    });
  });

  it('marks what the server refuses in a recipe it is asked to save, and does not ask to replace', async () => {
    const h = harness();
    h.composition.putRecipe.mockRejectedValue(
      new ApiClientError({
        kind: 'api',
        code: 'image.invalid_recipe',
        message: 'm',
        status: 400,
        fields: [
          { field: 'name', code: 'name', message: 'bad name' },
          { field: 'roles.blue.channel', code: 'channel', message: 'bad channel' },
        ],
      }),
    );
    const { user } = await open(h);
    await chooseExample(user);
    await user.click(screen.getByRole('button', { name: 'Save recipe' }));
    await settle();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByText('The name is empty, too long or has characters that cannot be printed.')).toBeInTheDocument();
    expect(within(role('blue')).getByText('The channel is not valid: use letters, digits, _ and -.')).toBeInTheDocument();
  });

  it('says a built-in identifier cannot be replaced when the server answers that it exists after the confirmation', async () => {
    const h = harness();
    h.composition.putRecipe.mockRejectedValue(new ApiClientError({ kind: 'api', code: 'image.recipe_exists', message: 'm', status: 409, errorClass: 'conflict' }));
    const { user } = await open(h);
    await chooseExample(user);
    await user.click(screen.getByRole('button', { name: 'Save recipe' }));
    await user.click(within(await screen.findByRole('dialog', { name: 'Replace the recipe?' })).getByRole('button', { name: 'Replace' }));
    await settle();
    expect(screen.getByText('This identifier belongs to a built-in example and cannot be replaced. Choose another name.')).toBeInTheDocument();
  });

  it('shows a library that is full, as the server says it, when it answers so', async () => {
    const h = harness();
    h.composition.putRecipe.mockRejectedValue(
      new ApiClientError({ kind: 'api', code: 'image.recipe_library_full', message: 'm', status: 429, errorClass: 'resource_limit_exceeded' }),
    );
    const { user } = await open(h);
    await chooseExample(user);
    await user.click(screen.getByRole('button', { name: 'Save recipe' }));
    await settle();
    expect(screen.getByText('The most recipes are already saved. Delete one first.')).toBeInTheDocument();
  });
});

describe('the saved versions of a composition', () => {
  const chainVersion: EnhancementVersion = {
    id: 'aa'.repeat(16),
    kind: 'enhanced',
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 10,
    channels: 1,
    sizeBytes: 12_345_678,
    createdAt: '2026-11-18T09:00:00.000Z',
    fileName: 'chain-version.png',
    checksum: 'f'.repeat(64),
    checksumAlgorithm: 'sha256',
    chain: [{ id: 'invert', version: 1, parameters: {} }],
    digest: 'abcd1234',
    available: true,
    derivation: 'chain',
  };
  const removed = compositionVersion({
    parents: [
      { role: 'red', id: SOURCE_IDS['7'], channel: '7', available: true },
      { role: 'green', id: SOURCE_IDS['13'], channel: '13', available: false },
      { role: 'blue', id: SOURCE_IDS['15'], channel: '15', available: true },
    ],
  });

  const card = (name: string): HTMLElement => {
    const found = [...document.querySelectorAll<HTMLElement>('.enhance-version')].find((item) => item.textContent.includes(name));
    if (found === undefined) throw new Error(`no version ${name}`);
    return found;
  };

  it('lists a composition with its parents by role and channel, the colour it is, and its recipe, beside a chain version', async () => {
    const h = harness({ versions: [removed, chainVersion] });
    await open(h, undefined, false);
    const composed = card('goes-19_enhanced');
    expect(within(composed).getByText('RGB composition', { selector: '.badge' })).toBeInTheDocument();
    expect(composed).toHaveTextContent('RGB colour');
    expect(composed).toHaveTextContent('Recipe: Infrared 7 / 13 / 15, plain');
    expect(composed).toHaveTextContent('beef0123');
    const parents = within(composed).getByRole('list', { name: 'Sources' });
    expect(within(parents).getAllByRole('listitem').map((item) => item.getAttribute('data-role'))).toEqual(['red', 'green', 'blue']);
    expect(within(parents).getByText('Red')).toBeInTheDocument();
    expect(parents.querySelector('[data-role="red"]')).toHaveTextContent('Red: Channel 7');
    const openRed = within(parents).getByRole('link', { name: 'Open the Red source in the viewer' });
    expect(openRed).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${SOURCE_IDS['7']}`);
    expect(openRed).toHaveTextContent('Open the Red source in the viewer');
    expect(openRed).not.toHaveAttribute('aria-label');
    // A parent that is gone from the index is shown as removed, with no link to it.
    expect(parents.querySelector('[data-role="green"]')).toHaveTextContent('Green: Channel 13');
    expect(within(parents.querySelector<HTMLElement>('[data-role="green"]') ?? parents).getByText('Removed')).toBeInTheDocument();
    expect(within(parents).queryByRole('link', { name: 'Open the Green source in the viewer' })).not.toBeInTheDocument();
    expect(within(composed).getByRole('link', { name: 'Open in viewer' })).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${COMPOSITION_ID}`);
    // It has no chain to load; it has a recipe to load.
    expect(within(composed).queryByRole('button', { name: 'Load chain into editor' })).not.toBeInTheDocument();
    expect(composed).not.toHaveTextContent('The chain of this version is not recorded.');
    expect(within(composed).getByRole('button', { name: 'Load recipe into editor' })).toBeInTheDocument();
    // The chain version is as before.
    const chained = card('chain-version');
    expect(within(chained).getByRole('button', { name: 'Load chain into editor' })).toBeInTheDocument();
    expect(within(chained).queryByRole('button', { name: 'Load recipe into editor' })).not.toBeInTheDocument();
  });

  it('says the recipe is not recorded when its metadata is damaged, and offers no recipe to load', async () => {
    const h = harness({ versions: [compositionVersion({ recipe: undefined, recipeDigest: undefined })] });
    await open(h, undefined, false);
    const composed = card('goes-19_enhanced');
    expect(composed).toHaveTextContent('The recipe of this composition is not recorded.');
    expect(within(composed).queryByRole('button', { name: 'Load recipe into editor' })).not.toBeInTheDocument();
  });

  it('loads its recipe into the composition editor, opening the mode', async () => {
    const h = harness({ versions: [removed] });
    const { user } = await open(h, undefined, false);
    await user.click(within(card('goes-19_enhanced')).getByRole('button', { name: 'Load recipe into editor' }));
    await settle();
    await settle();
    expect(screen.getByRole('tab', { name: 'RGB composition' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByLabelText('Name')).toHaveValue('Infrared 7 / 13 / 15, plain');
    expect(screen.getByLabelText('Channel for Red')).toHaveValue('7');
    expect(screen.getByLabelText('Channel for Blue')).toHaveValue('15');
    expect(screen.getByLabelText('Recipe')).toHaveValue('custom');
  });

  it('marks the composition that was just stored', async () => {
    const h = harness();
    const { user } = await open(h);
    await chooseExample(user);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save composition' })).toBeEnabled();
    });
    h.stored.push(compositionVersion());
    await user.click(screen.getByRole('button', { name: 'Save composition' }));
    await settle();
    await settle();
    const composed = card('goes-19_enhanced');
    expect(composed).toHaveAttribute('data-highlighted', 'true');
    expect(within(composed).getByText('New')).toBeInTheDocument();
  });
});

describe('the composition mode in Brazilian Portuguese', () => {
  it('is translated: the mode, the recipe, the example label, the roles, the reasons and the save', async () => {
    const h = harness({ catalog: catalog({ examples: [EXAMPLE, ODD_EXAMPLE] }) });
    const { user } = await open(h, 'pt-BR');
    expect(screen.getByRole('tab', { name: 'Cadeia de operações' })).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText('Receita'), 'Odd channels');
    await settle();
    await settle();
    expect(screen.getByText('Exemplo, não é um produto calibrado', { selector: '.alert-title' })).toBeInTheDocument();
    expect(screen.getByLabelText('Canal de Vermelho')).toHaveValue('7');
    expect(within(role('green')).getByText('Ausente')).toBeInTheDocument();
    expect(within(role('green')).getByText('Nenhuma original completa do canal 8 foi recebida nesta varredura.')).toBeInTheDocument();
    expect(within(role('blue')).getByText('Recusada')).toBeInTheDocument();
    expect(within(role('blue')).getByText(/O arquivo foi recebido incompleto, então não pode ser fonte/, { selector: 'p span' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Guardar composição' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Guardar receita' })).toBeInTheDocument();
    expect(within(role('finish')).getByRole('button', { name: /Ajustar os passos finais · 0 passo/ })).toBeInTheDocument();
  });

  it('shows the example of the server in Portuguese and the stored composition in words', async () => {
    const h = harness();
    const { user } = await open(h, 'pt-BR');
    await user.selectOptions(screen.getByLabelText('Receita'), 'Infravermelho 7 / 13 / 15, simples');
    await settle();
    await settle();
    expect(screen.getByText(/Exemplo, não é um produto calibrado\. Os canais 7 \(janela de onda curta\)/)).toBeInTheDocument();
    expect(screen.getByText('Precisa dos canais 7, 13, 15.')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Guardar composição' })).toBeEnabled();
    });
    await user.click(screen.getByRole('button', { name: 'Guardar composição' }));
    await settle();
    const done = screen.getByText('Composição guardada', { selector: '.alert-title' }).closest('.alert');
    if (!(done instanceof HTMLElement)) throw new Error('alert');
    expect(within(done).getByText('Vermelho: Canal 7')).toBeInTheDocument();
  });
});

describe('the accessibility of the composition mode', () => {
  it.each([[undefined], ['pt-BR' as const]])('has no violation with a recipe loaded, the steps open and a picture shown (%s)', async (language) => {
    const h = harness({ catalog: catalog({ examples: [EXAMPLE, ODD_EXAMPLE] }), versions: [compositionVersion()] });
    const { user, container } = await open(h, language);
    await user.selectOptions(screen.getByLabelText(language === 'pt-BR' ? 'Receita' : 'Recipe'), language === 'pt-BR' ? 'Infravermelho 7 / 13 / 15, simples' : 'Infrared 7 / 13 / 15, plain');
    await settle();
    await settle();
    await user.click(within(role('red')).getByRole('button', { name: /Adjust|Ajustar/ }));
    await user.click(within(role('finish')).getByRole('button', { name: /Adjust|Ajustar/ }));
    await waitFor(() => {
      expect(screen.getAllByRole('img').some((img) => img.getAttribute('alt')?.startsWith(language === 'pt-BR' ? 'Prévia' : 'Preview'))).toBe(true);
    });
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('has no violation when roles are missing or refused, and the controls are named', async () => {
    const h = harness({ catalog: catalog({ examples: [ODD_EXAMPLE] }) });
    const { user, container } = await open(h);
    await chooseExample(user, 'Odd channels');
    expect(await accessibilityViolations(container)).toEqual([]);
    for (const name of ['Recipe', 'Name', 'Description', 'Channel for Red', 'Channel for Green', 'Channel for Blue']) {
      expect(screen.getByLabelText(name)).toBeInTheDocument();
    }
  });
});
