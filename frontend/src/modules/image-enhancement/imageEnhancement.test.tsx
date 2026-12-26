// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { ChainStep, EnhancementVersion, OperationInfo, OperationList, SavedEnhancement } from '../../api/enhancement';
import { ApiClientError } from '../../api/errors';
import type { ProductDetail } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageViewerPage, type ViewerServices } from '../image-viewer/ImageViewerPage';
import { enhancementLink } from './address';
import { ImageEnhancementPage, type EnhancementServices } from './ImageEnhancementPage';

const ID = 'ab'.repeat(16);
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

// Synthetic products and answers of the shape of the API (the backend contract is crates/swr-api/tests/enhance.rs).
function product(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: ID,
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:05:00.000Z',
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

const pct = (name: string, max = 10_000, fallback = 0) =>
  ({ name, type: 'integer', min: 0, max, default: fallback, scale: 100, unit: '%' }) as const;

const INVERT: OperationInfo = { id: 'invert', version: 1, bitDepth: 'preserved', channels: 'gray', parameters: [] };
const CROP: OperationInfo = {
  id: 'crop',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [pct('left', 9999), pct('top', 9999), pct('right', 9999), pct('bottom', 9999)],
};
const ROTATE: OperationInfo = {
  id: 'rotate',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [{ name: 'angle', type: 'choice', options: ['90', '180', '270'], default: '90', unit: '°' }],
};
const LEVELS: OperationInfo = {
  id: 'levels',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [pct('blackPoint'), pct('whitePoint', 10_000, 10_000)],
};
// An operation no catalog knows: its name falls back to its identifier, and it has a boolean and a plain integer.
const SHARPEN: OperationInfo = {
  id: 'emboss',
  version: 2,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [
    { name: 'radius', type: 'integer', min: 1, max: 10, default: 2, scale: 1, unit: 'px' },
    { name: 'strong', type: 'boolean', default: false, unit: '' },
  ],
};

function operationList(maxSteps = 16): OperationList {
  return { operations: [INVERT, CROP, ROTATE, LEVELS, SHARPEN], maxSteps, minPreviewSide: 64, maxPreviewSide: 2048 };
}

function version(id: string, chain: ChainStep[] | null, changes: Partial<EnhancementVersion> = {}): EnhancementVersion {
  return {
    id,
    kind: 'enhanced',
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 10,
    channels: 1,
    sizeBytes: 12_345_678,
    createdAt: '2026-11-18T10:00:00.000Z',
    fileName: 'goes-19_image-abi_C13_20261114T120500Z_derived-enhanced.png',
    checksum: 'f'.repeat(64),
    checksumAlgorithm: 'sha256',
    chain,
    digest: 'abcd1234',
    available: true,
    ...changes,
  };
}

const bodyOf = (init: RequestInit | undefined): string => (typeof init?.body === 'string' ? init.body : '');
const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

function previewResponse(width = 1024, headers: Record<string, string> = {}): Response {
  return new Response(PNG, {
    headers: {
      'Content-Type': 'image/png',
      'X-Image-Width': String(width),
      'X-Image-Height': String(width),
      'X-Source-Width': '5424',
      'X-Source-Height': '5424',
      'X-Image-Bit-Depth': '10',
      'X-Image-Reduced': 'true',
      ...headers,
    },
  });
}

function problem(code: string, status: number, fields: { field: string; code: string; message: string }[] = [], headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify({ error: { code, class: 'invalid_input', message: 'm', requestId: 'req-1', fields } }), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  });
}

interface Options {
  readonly found?: ProductDetail | Error;
  readonly operations?: OperationList | Error;
  readonly versions?: EnhancementVersion[];
  readonly maxSteps?: number;
  readonly preview?: (body: { chain: ChainStep[]; maxSide: number }, call: number) => Promise<Response> | Response;
  readonly save?: (chain: readonly ChainStep[]) => Promise<SavedEnhancement>;
}

function harness(options: Options = {}) {
  let call = 0;
  const getProduct = vi.fn<EnhancementServices['api']['getProduct']>(() =>
    options.found instanceof Error ? Promise.reject(options.found) : Promise.resolve(options.found ?? product()),
  );
  const getImageOperations = vi.fn<EnhancementServices['api']['getImageOperations']>(() =>
    options.operations instanceof Error
      ? Promise.reject(options.operations)
      : Promise.resolve(options.operations ?? operationList(options.maxSteps)),
  );
  const stored = [...(options.versions ?? [])];
  const getEnhancements = vi.fn<EnhancementServices['api']['getEnhancements']>(() => Promise.resolve({ items: [...stored], maxVersions: 100 }));
  const saveEnhancement = vi.fn<EnhancementServices['api']['saveEnhancement']>((_id, chain) => {
    if (options.save !== undefined) return options.save(chain);
    const saved = version('11'.repeat(16), chain.map((step) => ({ ...step })));
    stored.push(saved);
    return Promise.resolve({ created: true, version: saved });
  });
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = urlOf(input);
    if (url.endsWith('/enhancements/preview')) {
      call += 1;
      const body = JSON.parse(bodyOf(init)) as { chain: ChainStep[]; maxSide: number };
      return Promise.resolve((options.preview ?? (() => previewResponse()))(body, call));
    }
    return Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/png', 'X-Image-Variant': 'display-rendition' } }));
  });
  const services: EnhancementServices = {
    api: {
      getProduct,
      getImageOperations,
      getEnhancements,
      saveEnhancement,
      getImageTables: () => Promise.resolve({ builtin: [], imported: [], limits: { maxBytes: 65_536, maxStrip: 4096, maxImported: 32, maxTextBytes: 8192, maxName: 64 } }),
      importImageTable: () => Promise.reject(new Error('not used here')),
      deleteImageTable: () => Promise.reject(new Error('not used here')),
    },
    fetcher,
    debounceMs: 5,
    busyDelayMs: 5,
    retryDelayMs: 0,
  };
  const previews = () =>
    fetcher.mock.calls
      .filter(([input]) => urlOf(input).endsWith('/enhancements/preview'))
      .map(([, init]) => JSON.parse(bodyOf(init)) as { chain: ChainStep[]; maxSide: number });
  return { services, getProduct, getImageOperations, getEnhancements, saveEnhancement, fetcher, previews };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: ReturnType<typeof harness>, address = `/image-enhancement?product=${ID}&page=2&size=24`, language?: 'pt-BR') {
  const router = createMemoryRouter(
    [
      { path: '/image-enhancement', element: <ImageEnhancementPage services={h.services} /> },
      { path: '/image-viewer', element: <p>the viewer</p> },
      { path: '/image-gallery', element: <p>the gallery</p> },
    ],
    { initialEntries: [address] },
  );
  const view = render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return { router, ...view };
}

async function addStep(user: ReturnType<typeof userEvent.setup>, name: string) {
  await user.selectOptions(screen.getByLabelText('Operation'), name);
  await user.click(screen.getByRole('button', { name: 'Add step' }));
}

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
});

afterEach(() => {
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the Image Enhancement screen', () => {
  it('shows the product, an empty chain that is the untouched original, and asks for no preview', async () => {
    const h = harness();
    await open(h);
    expect(screen.getByRole('heading', { level: 1, name: 'Image Enhancement' })).toBeInTheDocument();
    expect(screen.getByText(/goes-19 · Channel C13/)).toBeInTheDocument();
    expect(screen.getByText('No step yet')).toBeInTheDocument();
    expect(screen.getAllByText(/never modified/i).length).toBeGreaterThan(0);
    // The original picture is asked at 1024 px on a narrow window; nothing is previewed for an empty chain.
    expect(h.fetcher.mock.calls.some(([input]) => urlOf(input) === `/api/v1/products/${ID}/image?maxSide=1024`)).toBe(true);
    expect(h.previews()).toEqual([]);
    expect(screen.getByText('The chain has no step: this is the original.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save as a new version' })).toBeDisabled();
    expect(screen.getByText('Add at least one step to save a version.')).toBeInTheDocument();
    // The way back leads to the viewer of this product with the gallery page it came from.
    const back = screen.getByRole('link', { name: 'Back to the viewer' });
    expect(back).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${ID}`);
  });

  it('builds the form of an operation from its descriptors: a scaled integer, a choice and a boolean', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Levels');
    // An integer with a scale of 100 and the unit %: shown as 0.00 and 100.00, a number box and a slider.
    const black = screen.getByLabelText('Black point (%)');
    expect(black).toHaveValue('0.00');
    expect(screen.getByLabelText('White point (%)')).toHaveValue('100.00');
    expect(screen.getByRole('slider', { name: 'Black point, slider' })).toHaveAttribute('max', '10000');
    await addStep(user, 'Rotate');
    const angle = screen.getByLabelText('Angle');
    expect(angle).toHaveValue('90');
    expect(within(angle).getByRole('option', { name: '270 °' })).toBeInTheDocument();
    // An operation with no catalog text is shown by its identifier, with its own descriptors.
    await addStep(user, 'emboss');
    expect(screen.getByRole('heading', { level: 3, name: '3. emboss' })).toBeInTheDocument();
    expect(screen.getByLabelText('radius (px)')).toHaveValue('2');
    const strong = screen.getByRole('switch', { name: 'strong' });
    expect(strong).not.toBeChecked();
    await user.click(strong);
    expect(strong).toBeChecked();
  });

  it('asks for the preview of the chain only after the changes stop, with every parameter', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(screen.getByLabelText('Operation'), { target: { value: 'levels' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add step' }));
    const black = screen.getByLabelText('Black point (%)');
    // Three changes in a row: one request, with the last value (20.00 % is 2000).
    fireEvent.change(black, { target: { value: '5' } });
    fireEvent.change(black, { target: { value: '10' } });
    fireEvent.change(black, { target: { value: '20' } });
    await waitFor(() => {
      expect(h.previews()).toHaveLength(1);
    });
    await settle();
    expect(h.previews()).toHaveLength(1);
    expect(h.previews()[0]).toEqual({
      chain: [{ id: 'levels', version: 1, parameters: { blackPoint: 2000, whitePoint: 10_000 } }],
      maxSide: 1024,
    });
    // The picture and what the server said about it.
    const enhanced = screen.getByRole('img', { name: /Enhanced: goes-19/ });
    expect(enhanced).toHaveAttribute('src', expect.stringMatching(/^blob:test\//));
    expect(screen.getByText(/Preview 1,024 × 1,024 px of an image of 5,424 × 5,424 px/)).toBeInTheDocument();
    expect(screen.getByText(/The preview is reduced; the stored version has the full size/)).toBeInTheDocument();
    expect(screen.getByText(/Image bit depth: 10 bit\. The preview shows 8 bits; the stored version keeps 10\./)).toBeInTheDocument();
  });

  it('ignores the answer of a request that was superseded', async () => {
    let releaseFirst: (response: Response) => void = () => undefined;
    const h = harness({
      preview: (_body, call) =>
        call === 1
          ? new Promise<Response>((resolve) => {
              releaseFirst = resolve;
            })
          : previewResponse(777),
    });
    await open(h);
    fireEvent.change(screen.getByLabelText('Operation'), { target: { value: 'invert' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add step' }));
    await waitFor(() => {
      expect(h.previews()).toHaveLength(1);
    });
    // Another change while the first request is in flight.
    fireEvent.change(screen.getByLabelText('Operation'), { target: { value: 'rotate' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add step' }));
    await waitFor(() => {
      expect(h.previews()).toHaveLength(2);
    });
    await settle();
    expect(screen.getByText(/Preview 777 × 777 px/)).toBeInTheDocument();
    // The first answer arrives late: it changes nothing.
    await act(async () => {
      releaseFirst(previewResponse(111));
      await Promise.resolve();
    });
    await settle();
    expect(screen.getByText(/Preview 777 × 777 px/)).toBeInTheDocument();
    expect(screen.queryByText(/Preview 111/)).not.toBeInTheDocument();
  });

  it('edits the chain: moves a step, resets it and removes it', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Invert');
    await addStep(user, 'Levels');
    await addStep(user, 'Rotate');
    const titles = () => screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent);
    expect(titles()).toEqual(['1. Invert', '2. Levels', '3. Rotate']);
    await user.click(screen.getByRole('button', { name: 'Move Rotate up' }));
    expect(titles()).toEqual(['1. Invert', '2. Rotate', '3. Levels']);
    // The first cannot go up and the last cannot go down.
    expect(screen.getByRole('button', { name: 'Move Invert up' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Move Levels down' })).toBeDisabled();
    // A step with default values has nothing to reset; a changed one has.
    const reset = screen.getByRole('button', { name: 'Reset Levels to its default values' });
    expect(reset).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Black point (%)'), { target: { value: '30' } });
    expect(reset).toBeEnabled();
    await user.click(reset);
    expect(screen.getByLabelText('Black point (%)')).toHaveValue('0.00');
    await user.click(screen.getByRole('button', { name: 'Remove Invert' }));
    expect(titles()).toEqual(['1. Rotate', '2. Levels']);
    // Reset to original clears the chain.
    await user.click(screen.getByRole('button', { name: 'Reset to original' }));
    expect(screen.getByText('No step yet')).toBeInTheDocument();
  });

  it('stops adding at the most steps the server allows, and says so', async () => {
    const user = userEvent.setup();
    const h = harness({ maxSteps: 2 });
    await open(h);
    await addStep(user, 'Invert');
    await addStep(user, 'Invert');
    expect(screen.getByRole('button', { name: 'Add step' })).toBeDisabled();
    expect(screen.getByText('The chain has the most steps it can have (2).')).toBeInTheDocument();
  });

  it('marks a value outside its range, asks for no preview and blocks saving until it is fixed', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Levels');
    await waitFor(() => {
      expect(h.previews()).toHaveLength(1);
    });
    const black = screen.getByLabelText('Black point (%)');
    fireEvent.change(black, { target: { value: '150' } });
    expect(screen.getByText('Use a value from 0.00 to 100.00.')).toBeInTheDocument();
    expect(black).toBeInvalid();
    expect(screen.getByRole('button', { name: 'Save as a new version' })).toBeDisabled();
    expect(screen.getByText('Fix the marked values to save.')).toBeInTheDocument();
    expect(screen.getByText(/A value is not valid yet, so the preview is not updated/)).toBeInTheDocument();
    await settle();
    expect(h.previews()).toHaveLength(1);
    // Text that is not a number is marked too.
    fireEvent.change(black, { target: { value: 'abc' } });
    expect(screen.getByText('Enter a number.')).toBeInTheDocument();
    fireEvent.change(black, { target: { value: '10' } });
    await waitFor(() => {
      expect(h.previews()).toHaveLength(2);
    });
    expect(screen.queryByText('Use a value from 0.00 to 100.00.')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save as a new version' })).toBeEnabled();
  });

  it('switches between the enhanced picture, the original and both side by side', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await addStep(user, 'Invert');
    await waitFor(() => {
      expect(screen.getByRole('img', { name: /Enhanced:/ })).toBeInTheDocument();
    });
    expect(screen.queryByRole('img', { name: /Original:/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'Original' }));
    expect(screen.getByRole('img', { name: /Original:/ })).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: /Enhanced:/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'Side by side' }));
    expect(screen.getByRole('img', { name: /Enhanced:/ })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Original:/ })).toBeInTheDocument();
  });

  it('waits out a busy server and asks again, then shows the picture', async () => {
    let release: (response: Response) => void = () => undefined;
    const h = harness({
      preview: (_body, call) =>
        call === 1
          ? problem('image.enhancement_busy', 429, [], { 'Retry-After': '2' })
          : new Promise<Response>((resolve) => {
              release = resolve;
            }),
    });
    await open(h);
    fireEvent.change(screen.getByLabelText('Operation'), { target: { value: 'invert' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add step' }));
    await waitFor(() => {
      expect(h.previews()).toHaveLength(2);
    });
    expect(screen.getByText('The server is busy')).toBeInTheDocument();
    expect(screen.getByText(/asked for again in 2 s/)).toBeInTheDocument();
    await act(async () => {
      release(previewResponse(512));
      await Promise.resolve();
    });
    await settle();
    expect(screen.getByText(/Preview 512 × 512 px/)).toBeInTheDocument();
    expect(screen.queryByText('The server is busy')).not.toBeInTheDocument();
  });

  it('shows another failure of the preview with the standard error and a way to try again', async () => {
    const user = userEvent.setup();
    let ok = false;
    const h = harness({
      preview: () => (ok ? previewResponse() : problem('image.enhancement_unavailable', 422)),
    });
    await open(h);
    await addStep(user, 'Invert');
    await waitFor(() => {
      expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    });
    expect(screen.getByText('This image cannot be enhanced.')).toBeInTheDocument();
    ok = true;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => {
      expect(screen.queryByText('This image cannot be enhanced.')).not.toBeInTheDocument();
    });
    // The error leaves as soon as the preview is asked again; the picture comes after it.
    expect(await screen.findByText(/Preview 1,024 × 1,024 px/)).toBeInTheDocument();
  });

  it('puts the problems of the server next to the step and the parameter they name', async () => {
    const h = harness({
      preview: () =>
        problem('image.invalid_chain', 400, [
          { field: 'chain[0].parameters.blackPoint', code: 'image.invalid_chain', message: 'The value is outside what the parameter accepts.' },
          { field: 'chain[0]', code: 'image.invalid_chain', message: 'the black point must be below the white point' },
          { field: 'chain', code: 'image.invalid_chain', message: 'A sentence this version does not know.' },
        ]),
    });
    await open(h);
    fireEvent.change(screen.getByLabelText('Operation'), { target: { value: 'levels' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add step' }));
    await waitFor(() => {
      expect(screen.getByText('The value is outside what this parameter accepts.')).toBeInTheDocument();
    });
    const step = screen.getByRole('heading', { level: 3, name: '1. Levels' }).closest('li');
    expect(step).not.toBeNull();
    if (step === null) return;
    expect(within(step).getByText('The black point must be below the white point.')).toBeInTheDocument();
    expect(within(step).getByText('The value is outside what this parameter accepts.')).toBeInTheDocument();
    // A message the table does not know is shown as the server wrote it, not dropped.
    expect(screen.getByText('A sentence this version does not know.')).toBeInTheDocument();
    expect(screen.getByText('The server did not accept the chain. See the marked steps.')).toBeInTheDocument();
    // Changing the chain clears what the server said about the previous one.
    fireEvent.click(screen.getByRole('button', { name: 'Remove Levels' }));
    expect(screen.queryByText('A sentence this version does not know.')).not.toBeInTheDocument();
  });
});

describe('storing a version', () => {
  it('sends the chain, shows what was stored with a download and lists it among the saved versions', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    expect(screen.getByText('No saved version')).toBeInTheDocument();
    await addStep(user, 'Levels');
    fireEvent.change(screen.getByLabelText('White point (%)'), { target: { value: '90' } });
    await user.click(screen.getByRole('button', { name: 'Save as a new version' }));
    await waitFor(() => {
      expect(screen.getByText('Version stored')).toBeInTheDocument();
    });
    expect(h.saveEnhancement).toHaveBeenCalledWith(ID, [{ id: 'levels', version: 1, parameters: { blackPoint: 0, whitePoint: 9000 } }]);
    const alert = screen.getByText('Version stored').closest('.alert');
    expect(alert).not.toBeNull();
    if (alert === null || !(alert instanceof HTMLElement)) return;
    expect(within(alert).getByText('goes-19_image-abi_C13_20261114T120500Z_derived-enhanced.png')).toBeInTheDocument();
    expect(within(alert).getByText('10 bit')).toBeInTheDocument();
    expect(within(alert).getByRole('link', { name: 'Download' })).toHaveAttribute(
      'href',
      `/api/v1/products/${ID}/exports/${'11'.repeat(16)}/download`,
    );
    // The list of versions is read again and shows the new one, marked, with its chain.
    await waitFor(() => {
      expect(screen.queryByText('No saved version')).not.toBeInTheDocument();
    });
    expect(h.getEnhancements).toHaveBeenCalledTimes(2);
    const card = document.querySelector('.enhance-version');
    expect(card).not.toBeNull();
    if (!(card instanceof HTMLElement)) return;
    expect(within(card).getByText('New')).toBeInTheDocument();
    expect(within(card).getByText(/Levels/)).toBeInTheDocument();
    expect(within(card).getByText(/White point: 90.00 %/)).toBeInTheDocument();
  });

  it('says so when the same chain had already been stored', async () => {
    const user = userEvent.setup();
    const existing = version('22'.repeat(16), [{ id: 'invert', version: 1, parameters: {} }]);
    const h = harness({
      versions: [existing],
      save: () => Promise.resolve({ created: false, version: existing }),
    });
    await open(h);
    await addStep(user, 'Invert');
    await user.click(screen.getByRole('button', { name: 'Save as a new version' }));
    await waitFor(() => {
      expect(screen.getByText('Already stored')).toBeInTheDocument();
    });
    expect(screen.getByText(/nothing was written again/)).toBeInTheDocument();
    expect(screen.queryByText('Version stored')).not.toBeInTheDocument();
  });

  it('puts the field errors of a refused chain next to their step, not in a generic message', async () => {
    const user = userEvent.setup();
    const h = harness({
      save: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.invalid_chain',
            message: 'The operation chain is not valid.',
            status: 400,
            errorClass: 'invalid_input',
            fields: [{ field: 'chain[1].parameters.angle', code: 'image.invalid_chain', message: 'The value is outside what the parameter accepts.' }],
          }),
        ),
    });
    await open(h);
    await addStep(user, 'Invert');
    await addStep(user, 'Rotate');
    await user.click(screen.getByRole('button', { name: 'Save as a new version' }));
    await waitFor(() => {
      expect(screen.getByText('The value is outside what this parameter accepts.')).toBeInTheDocument();
    });
    const step = screen.getByRole('heading', { level: 3, name: '2. Rotate' }).closest('li');
    if (step === null) throw new Error('step');
    expect(within(step).getByText('The value is outside what this parameter accepts.')).toBeInTheDocument();
    expect(screen.queryByText('Version stored')).not.toBeInTheDocument();
  });

  it('shows a busy server as the standard error and keeps the chain', async () => {
    const user = userEvent.setup();
    const h = harness({
      save: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.enhancement_busy',
            message: 'busy',
            status: 429,
            errorClass: 'resource_limit_exceeded',
            requestId: 'req-9',
          }),
        ),
    });
    await open(h);
    await addStep(user, 'Invert');
    await user.click(screen.getByRole('button', { name: 'Save as a new version' }));
    await waitFor(() => {
      expect(screen.getByText('The server is busy with other enhancements. Try again in a moment.')).toBeInTheDocument();
    });
    expect(screen.getByText('Request ID: req-9')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 3, name: '1. Invert' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save as a new version' })).toBeEnabled();
  });

  it('disables saving while it runs and says why', async () => {
    const user = userEvent.setup();
    let finish: (saved: SavedEnhancement) => void = () => undefined;
    const h = harness({
      save: () =>
        new Promise<SavedEnhancement>((resolve) => {
          finish = resolve;
        }),
    });
    await open(h);
    await addStep(user, 'Invert');
    await user.click(screen.getByRole('button', { name: 'Save as a new version' }));
    expect(screen.getByRole('button', { name: 'Save as a new version' })).toBeDisabled();
    expect(screen.getByText('Saving…')).toBeInTheDocument();
    await act(async () => {
      finish({ created: true, version: version('33'.repeat(16), [{ id: 'invert', version: 1, parameters: {} }]) });
      await Promise.resolve();
    });
    await settle();
    expect(screen.getByRole('button', { name: 'Save as a new version' })).toBeEnabled();
  });

  it('loads the chain of a saved version into the editor, and says what it could not load', async () => {
    const user = userEvent.setup();
    const h = harness({
      versions: [
        version('44'.repeat(16), [
          { id: 'levels', version: 1, parameters: { blackPoint: 1500, whitePoint: 8500 } },
          { id: 'from-the-future', version: 1, parameters: {} },
        ]),
        version('55'.repeat(16), null, { available: false }),
      ],
    });
    await open(h);
    // A version with no recorded chain says so and cannot be loaded; a missing file is marked.
    expect(screen.getByText('The chain of this version is not recorded.')).toBeInTheDocument();
    expect(screen.getByText('File missing')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Load chain into editor' })).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Load chain into editor' }));
    expect(screen.getByLabelText('Black point (%)')).toHaveValue('15.00');
    expect(screen.getByLabelText('White point (%)')).toHaveValue('85.00');
    expect(screen.getByText('1 step of that chain uses an operation this server does not know and was left out.')).toBeInTheDocument();
    // Its picture is asked for on demand, at a bounded size.
    await user.click(screen.getAllByRole('button', { name: 'Show picture' })[0] as HTMLElement);
    expect(screen.getByRole('img', { name: /Picture of the saved version/ })).toHaveAttribute(
      'src',
      `/api/v1/products/${ID}/enhancements/${'44'.repeat(16)}/image?maxSide=1024`,
    );
    expect(screen.getAllByRole('link', { name: 'Download' })[0]).toHaveAttribute('href', `/api/v1/products/${ID}/exports/${'44'.repeat(16)}/download`);
  });
});

describe('enhanced versions in the gallery and the viewer', () => {
  it('links every saved version and the new one to the viewer, and says they are listed in the gallery as Enhanced', async () => {
    const user = userEvent.setup();
    const h = harness({ versions: [version('44'.repeat(16), [{ id: 'invert', version: 1, parameters: {} }])] });
    await open(h, `/image-enhancement?product=${ID}&page=2&size=24`);
    expect(screen.getByRole('link', { name: 'Open in viewer' })).toHaveAttribute(
      'href',
      `/image-viewer?page=2&size=24&product=${'44'.repeat(16)}`,
    );
    expect(screen.getByText(/listed in the Image Gallery under product type Enhanced/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Show them in the gallery' })).toHaveAttribute('href', '/image-gallery?type=enhanced');
    // After saving, the confirmation has the same links.
    await addStep(user, 'Invert');
    await user.click(screen.getByRole('button', { name: 'Save as a new version' }));
    await waitFor(() => {
      expect(screen.getByText('Version stored')).toBeInTheDocument();
    });
    const alert = screen.getByText('Version stored').closest('.alert');
    if (!(alert instanceof HTMLElement)) throw new Error('alert');
    expect(within(alert).getByRole('link', { name: 'Open in viewer' })).toHaveAttribute(
      'href',
      `/image-viewer?page=2&size=24&product=${'11'.repeat(16)}`,
    );
    expect(within(alert).getByRole('link', { name: 'Show them in the gallery' })).toHaveAttribute('href', '/image-gallery?type=enhanced');
    expect(within(alert).getByRole('link', { name: 'Download' })).toBeInTheDocument();
  });

  it('works on a version that is itself enhanced, and says so with a link to the received original', async () => {
    const user = userEvent.setup();
    const original = 'cd'.repeat(16);
    const h = harness({ found: product({ productType: 'enhanced', derivedFrom: original }) });
    await open(h);
    expect(screen.getByText('This image is itself an enhanced version')).toBeInTheDocument();
    expect(screen.getByText(/not of the received original/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the received original in the viewer' })).toHaveAttribute(
      'href',
      `/image-viewer?page=2&size=24&product=${original}`,
    );
    // The chain is built and stored for this product, as for any other.
    await addStep(user, 'Invert');
    await user.click(screen.getByRole('button', { name: 'Save as a new version' }));
    await waitFor(() => {
      expect(h.saveEnhancement).toHaveBeenCalledWith(ID, [{ id: 'invert', version: 1, parameters: {} }]);
    });
  });

  it('shows no such notice for a received image', async () => {
    const h = harness();
    await open(h);
    expect(screen.queryByText('This image is itself an enhanced version')).not.toBeInTheDocument();
  });
});

describe('the states of the screen', () => {
  it('says no image was chosen when the address has none, and leads to the gallery', async () => {
    const h = harness();
    await open(h, '/image-enhancement?page=3');
    expect(screen.getByText('No image chosen')).toBeInTheDocument();
    expect(h.getProduct).not.toHaveBeenCalled();
    expect(screen.getAllByRole('link', { name: 'Back to the gallery' })[0]).toHaveAttribute('href', '/image-gallery?page=3');
  });

  it('says an image was not found without asking for an identifier that is not one', async () => {
    const h = harness();
    await open(h, '/image-enhancement?product=..%2F..%2Fetc');
    expect(screen.getByText('Image not found')).toBeInTheDocument();
    expect(h.getProduct).not.toHaveBeenCalled();
    const gone = harness({ found: new ApiClientError({ kind: 'api', code: 'image.product_not_found', message: 'm', status: 404 }) });
    await open(gone);
    expect(screen.getAllByText('Image not found').length).toBeGreaterThan(0);
  });

  it('says a product that is not an image cannot be enhanced', async () => {
    const h = harness({ found: product({ media: 'other', format: 'txt' }) });
    await open(h);
    expect(screen.getByText('This product is not an image')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add step' })).not.toBeInTheDocument();
  });

  it('shows Not Implemented when the server has no image service', async () => {
    const h = harness({ operations: new ApiClientError({ kind: 'api', code: 'api.not_implemented', message: 'm', status: 501 }) });
    await open(h);
    expect(screen.getByText('Not Implemented')).toBeInTheDocument();
    expect(screen.getByText('Image enhancement is not available')).toBeInTheDocument();
  });

  it('shows another failure with the standard error and a retry', async () => {
    const user = userEvent.setup();
    const h = harness({ operations: new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'm', status: null }) });
    await open(h);
    expect(screen.getByText('The application could not be reached. Check that it is running and try again.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(h.getImageOperations).toHaveBeenCalledTimes(2);
  });
});

describe('languages and accessibility', () => {
  it('is in Brazilian Portuguese, with the names of the operations from the catalog', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h, `/image-enhancement?product=${ID}`, 'pt-BR');
    expect(screen.getByText('Cadeia de operações')).toBeInTheDocument();
    expect(screen.getByText('Nenhum passo ainda')).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText('Operação'), 'Níveis');
    await user.click(screen.getByRole('button', { name: 'Adicionar passo' }));
    expect(screen.getByLabelText('Ponto preto (%)')).toHaveValue('0,00');
    expect(screen.getByRole('button', { name: 'Guardar como nova versão' })).toBeEnabled();
    expect(screen.getAllByText(/nunca é modificada/i).length).toBeGreaterThan(0);
    // A decimal comma is read as the operator writes it.
    fireEvent.change(screen.getByLabelText('Ponto preto (%)'), { target: { value: '12,5' } });
    await waitFor(() => {
      expect(h.previews().at(-1)?.chain[0]?.parameters).toEqual({ blackPoint: 1250, whitePoint: 10_000 });
    });
  });

  it('has no automated accessibility violation with a chain, a picture and saved versions', async () => {
    const user = userEvent.setup();
    const h = harness({ versions: [version('66'.repeat(16), [{ id: 'invert', version: 1, parameters: {} }])] });
    const { container } = await open(h);
    await addStep(user, 'Levels');
    await addStep(user, 'Rotate');
    await waitFor(() => {
      expect(screen.getByRole('img', { name: /Enhanced:/ })).toBeInTheDocument();
    });
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      expect(await accessibilityViolations(container), theme).toEqual([]);
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the Enhance action of the viewer', () => {
  it('opens the enhancement of the product with the gallery parameters it was reached with', async () => {
    const getProduct = vi.fn<ViewerServices['api']['getProduct']>(() => Promise.resolve(product()));
    const services: ViewerServices = {
      api: {
        getProduct,
        getProductNeighbors: () => Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
        getTilesManifest: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      },
      fetcher: () => Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/png', 'X-Image-Variant': 'original' } })),
      retryDelayMs: 0,
    };
    const router = createMemoryRouter(
      [
        { path: '/image-viewer', element: <ImageViewerPage services={services} /> },
        { path: '/image-enhancement', element: <p>the enhancement</p> },
      ],
      { initialEntries: [`/image-viewer?product=${ID}&page=2&size=24&satellite=goes-19`] },
    );
    render(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    await settle();
    await settle();
    const link = screen.getByRole('link', { name: 'Enhance' });
    const expected = enhancementLink(new URLSearchParams('page=2&size=24&satellite=goes-19'), ID);
    expect(link).toHaveAttribute('href', `${expected.pathname}${expected.search}`);
    expect(link).toHaveAttribute('href', `/image-enhancement?page=2&size=24&satellite=goes-19&product=${ID}`);
    await userEvent.click(link);
    await settle();
    expect(router.state.location.pathname).toBe('/image-enhancement');
    expect(screen.getByText('the enhancement')).toBeInTheDocument();
  });
});
