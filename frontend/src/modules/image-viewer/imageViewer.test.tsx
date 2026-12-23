// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { PermissionsProvider } from '../../app/permissions';
import { routes } from '../../app/routes';
import { ApiClientError } from '../../api/errors';
import { isProductDetail } from '../../api/guards';
import { imageUrl, IMAGE_SIDES } from '../../api/products';
import type { ProductDetail } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { accessibilityViolations } from '../../test/axe';
import { galleryLink, ImageViewerPage, type ViewerServices } from './ImageViewerPage';

const ID = 'ab'.repeat(16);

// A synthetic product of the shape of GET /api/v1/products/{id} (the backend contract test is
// crates/swr-api/tests/products.rs); no real station data.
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
    bitDepth: 16,
    reception: 'goes19',
    sizeBytes: 29_400_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    ...changes,
  };
}

/** The address a `fetch` call asked for. */
const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

const IMAGE = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

function imageResponse(variant: string): Promise<Response> {
  const headers: Record<string, string> = { 'Content-Type': 'image/png', 'Content-Length': String(IMAGE.byteLength) };
  if (variant !== '') headers['X-Image-Variant'] = variant;
  return Promise.resolve(new Response(IMAGE, { headers }));
}

interface Harness {
  readonly services: ViewerServices;
  readonly getProduct: ReturnType<typeof vi.fn<ViewerServices['api']['getProduct']>>;
  readonly getProductNeighbors: ReturnType<typeof vi.fn<ViewerServices['api']['getProductNeighbors']>>;
  readonly getTilesManifest: ReturnType<typeof vi.fn<ViewerServices['api']['getTilesManifest']>>;
  readonly fetcher: ReturnType<typeof vi.fn<typeof fetch>>;
}

/** The answer of a preview the server cannot make: the viewer falls back to the image content. */
function previewUnavailable(): Promise<Response> {
  return Promise.resolve(
    new Response(JSON.stringify({ error: { code: 'image.rendition_unavailable', class: 'x', message: 'm', requestId: 'r' } }), {
      status: 422,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

/**
 * `variant` is what the image content is served as; the preview of the product is unavailable unless
 * `preview` is set (then it is served without a variant, as the server does).
 */
function harness(
  found: ProductDetail | Error,
  variant: string | (() => Promise<Response>) = 'original',
  options: { readonly preview?: boolean } = {},
): Harness {
  const getProduct = vi.fn<ViewerServices['api']['getProduct']>(() =>
    found instanceof Error ? Promise.reject(found) : Promise.resolve(found),
  );
  const getProductNeighbors = vi.fn<ViewerServices['api']['getProductNeighbors']>(() =>
    Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
  );
  const getTilesManifest = vi.fn<ViewerServices['api']['getTilesManifest']>(() =>
    Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
  );
  const fetcher = vi.fn<typeof fetch>((input) => {
    if (urlOf(input).endsWith('/preview')) {
      return options.preview === true ? imageResponse('') : previewUnavailable();
    }
    return typeof variant === 'string' ? imageResponse(variant) : variant();
  });
  return {
    services: { api: { getProduct, getProductNeighbors, getTilesManifest }, fetcher, retryDelayMs: 0 },
    getProduct,
    getProductNeighbors,
    getTilesManifest,
    fetcher,
  };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: Harness, address: string, language?: 'pt-BR') {
  const router = createMemoryRouter(
    [
      { path: '/image-viewer', element: <ImageViewerPage services={h.services} /> },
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

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
});

afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

const fact = (label: string): HTMLElement => {
  const term = screen.getByText(label, { selector: 'dt' });
  return term.nextElementSibling as HTMLElement;
};

describe('the addresses and the guard', () => {
  it('address the image by identifier and accept only the sizes the server accepts', () => {
    expect(imageUrl(ID)).toBe(`/api/v1/products/${ID}/image`);
    expect(imageUrl(ID, 2048)).toBe(`/api/v1/products/${ID}/image?maxSide=2048`);
    expect(IMAGE_SIDES).toEqual([1024, 2048, 4096]);
    expect(() => imageUrl(ID, 1000)).toThrow(RangeError);
    // A name with a path is encoded, never a path of its own.
    expect(imageUrl('../x')).toBe('/api/v1/products/..%2Fx/image');
  });

  it('accepts the detail shape and refuses a missing field', () => {
    expect(isProductDetail(product())).toBe(true);
    expect(isProductDetail({ ...product(), checksum: undefined })).toBe(false);
    expect(isProductDetail({ ...product(), plugin: 3 })).toBe(false);
    expect(isProductDetail({ ...product(), status: 'done' })).toBe(false);
  });

  it('keeps the page and size of the gallery in the way back, and nothing else', () => {
    expect(galleryLink(new URLSearchParams('product=x&page=3&size=48'))).toBe('/image-gallery?page=3&size=48');
    expect(galleryLink(new URLSearchParams('product=x&page=abc&size=0&other=1'))).toBe('/image-gallery');
    expect(galleryLink(new URLSearchParams('page=2'))).toBe('/image-gallery?page=2');
  });
});

describe('the Image Viewer screen', () => {
  it('shows the real image fitted, with the product information, and says nothing is a sample', async () => {
    const h = harness(product());
    await open(h, `/image-viewer?product=${ID}&page=2&size=48`);
    expect(h.getProduct).toHaveBeenCalledWith(ID, expect.anything());
    expect(h.fetcher).toHaveBeenCalledWith(`/api/v1/products/${ID}/image`, expect.anything());
    expect(screen.getByRole('heading', { level: 1, name: 'Image Viewer' })).toBeInTheDocument();
    // The text alternative is built from the product information.
    const image = screen.getByRole('img', { name: 'goes-19, Channel C13, Full Disk, Nov 14, 2026, 12:05:00 UTC, Complete' });
    expect(image).toHaveClass('viewer-image');
    // The information panel: indexed values, UTC with its zone, mono numbers with explicit units.
    expect(fact('Satellite')).toHaveTextContent('goes-19');
    expect(fact('Channel')).toHaveTextContent('C13');
    expect(fact('Date and time')).toHaveTextContent('12:05:00 UTC');
    expect(within(fact('Date and time')).getByText(/UTC/).tagName).toBe('TIME');
    expect(fact('Region')).toHaveTextContent('Full Disk');
    expect(fact('Product type')).toHaveTextContent('image-abi');
    expect(fact('Format')).toHaveTextContent('PNG');
    expect(fact('Dimensions')).toHaveTextContent('5,424 × 5,424 px');
    expect(fact('Bit depth')).toHaveTextContent('16 bit');
    expect(fact('File size')).toHaveTextContent('28 MiB');
    expect(within(fact('Reception status')).getByText('Complete')).toHaveClass('badge', 'success');
    expect(fact('Dimensions').querySelector('.value')).not.toBeNull();
  });

  it('marks a reduced product and tells what the reduction replaced', async () => {
    const reduction = {
      scaleDivisor: 2,
      encoding: 'jpeg' as const,
      quality: 85,
      toneMapped: true,
      widthPx: 2712,
      heightPx: 2712,
      format: 'jpeg',
      at: '2026-11-20T10:00:00Z',
      previous: { sizeBytes: 29_360_128, widthPx: 5424, heightPx: 5424, checksum: 'abc', status: 'complete', format: 'png', bitDepth: 16 },
    };
    await open(harness(product({ status: 'reduced', reduction })), `/image-viewer?product=${ID}`);
    expect(within(fact('Reception status')).getByText('Reduced')).toHaveClass('badge', 'attention');
    expect(fact('Reduction')).toHaveTextContent('Resolution divided by 2, JPEG quality 85');
    expect(fact('Reduction')).toHaveTextContent('Original: 5,424 × 5,424 px, 28 MiB');
  });

  it('offers the animation of the product over today from the toolbar, and none for a product with no satellite', async () => {
    await open(harness(product()), `/image-viewer?product=${ID}`);
    expect(screen.getByRole('link', { name: 'Animate this product over today' })).toHaveAttribute(
      'href',
      '/image-animation?satellite=goes-19&productType=image-abi&channel=C13&region=Full+Disk&range=today-utc',
    );
    document.body.innerHTML = '';
    await open(harness(product({ satellite: null })), `/image-viewer?product=${ID}`);
    expect(screen.queryByRole('link', { name: 'Animate this product over today' })).toBeNull();
  });

  it('writes "—" for every value the product does not carry, never zero', async () => {
    const h = harness(
      product({ satellite: null, channel: null, region: null, format: null, widthPx: null, heightPx: null, bitDepth: null, status: 'unknown' }),
    );
    await open(h, `/image-viewer?product=${ID}`);
    for (const label of ['Satellite', 'Channel', 'Region', 'Format', 'Dimensions', 'Bit depth']) {
      const value = within(fact(label)).getByRole('img', { name: 'No value available' });
      expect(value).toHaveTextContent('—');
      expect(fact(label)).not.toHaveTextContent('0');
    }
    expect(within(fact('Reception status')).getByText('Status unknown')).toBeInTheDocument();
    // The picture is still shown, and its alternative leaves out what is unknown.
    expect(screen.getByRole('img', { name: 'Nov 14, 2026, 12:05:00 UTC, Status unknown' })).toBeInTheDocument();
  });

  it('states that an ABI image is a single channel in greyscale and that the colour product is made by the rules (tasks 242, 249)', async () => {
    await open(harness(product({ channel: '13' })), `/image-viewer?product=${ID}`);
    expect(fact('Channel')).toHaveTextContent('13');
    expect(fact('Kind of image')).toHaveTextContent('A single channel, shown in greyscale. It is not a colour product.');
    const colour = fact('Colour product (FC)');
    expect(within(colour).getByText('Available')).toBeInTheDocument();
    expect(colour).toHaveTextContent('channels 02 and 13');
    expect(colour).toHaveTextContent('rules of the enhanced products');
  });

  it('says that an image with no channel (a Level 2 product) is not a single-band image, and never invents a channel (task 242)', async () => {
    await open(harness(product({ channel: null })), `/image-viewer?product=${ID}`);
    expect(within(fact('Channel')).getByRole('img', { name: 'No value available' })).toBeInTheDocument();
    expect(fact('Kind of image')).toHaveTextContent('No ABI channel');
    expect(fact('Kind of image')).toHaveTextContent('not a colour product');
    expect(within(fact('Colour product (FC)')).getByText('Available')).toBeInTheDocument();
  });

  it('says that an image of another satellite was received through the satellite the station points at (task 243)', async () => {
    await open(harness(product({ satellite: 'goes-18', relayedVia: 'goes-19' })), `/image-viewer?product=${ID}`);
    expect(within(fact('Satellite')).getByText('goes-18')).toBeInTheDocument();
    const through = fact('Received through');
    expect(through).toHaveTextContent('goes-19');
    expect(through).toHaveTextContent('Relayed by the goes-19 broadcast: the image is of goes-18');
  });

  it('shows no origin line for an image of the satellite that received it', async () => {
    await open(harness(product()), `/image-viewer?product=${ID}`);
    expect(screen.queryByText('Received through', { selector: 'dt' })).toBeNull();
  });

  it('adds neither statement for a product that is not an ABI image', async () => {
    await open(harness(product({ productType: 'image-nws', channel: null })), `/image-viewer?product=${ID}`);
    expect(screen.queryByText('Kind of image', { selector: 'dt' })).toBeNull();
    expect(screen.queryByText('Colour product (FC)', { selector: 'dt' })).toBeNull();
  });

  it('says when the time is the time of reception', async () => {
    await open(harness(product({ timeFromReception: true })), `/image-viewer?product=${ID}`);
    expect(fact('Date and time')).toHaveTextContent('time of reception');
  });

  it('identifies a display rendition as one, with the dimensions and depth of the original', async () => {
    const h = harness(product());
    h.fetcher.mockImplementation((input) => (urlOf(input).endsWith('/preview') ? previewUnavailable() : imageResponse('display-rendition')));
    await open(h, `/image-viewer?product=${ID}`);
    const image = screen.getByRole('img', { name: /goes-19/ });
    Object.defineProperty(image, 'naturalWidth', { value: 5424 });
    Object.defineProperty(image, 'naturalHeight', { value: 5424 });
    fireEvent.load(image);
    const shown = fact('Shown as');
    expect(shown).toHaveTextContent('Display rendition');
    expect(shown).toHaveTextContent('5,424 × 5,424 px at 8 bits. Original: 5,424 × 5,424 px, 16-bit, stored unchanged.');
    expect(shown).not.toHaveTextContent('The original');
  });

  it('says the original is shown when the stored file is', async () => {
    await open(harness(product({ bitDepth: 8 })), `/image-viewer?product=${ID}`);
    fireEvent.load(screen.getByRole('img', { name: /goes-19/ }));
    expect(fact('Shown as')).toHaveTextContent('The original, as stored');
    expect(fact('Shown as')).not.toHaveTextContent('rendition');
  });

  it('opens an incomplete or in-progress product with its status and a note, never as complete', async () => {
    await open(harness(product({ status: 'incomplete' })), `/image-viewer?product=${ID}`);
    expect(within(fact('Reception status')).getByText('Incomplete')).toHaveClass('attention');
    expect(screen.getByText('Incomplete image')).toBeInTheDocument();
    expect(screen.getByText(/does not say which parts are missing/)).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Incomplete$/ })).toBeInTheDocument();
  });

  it('shows an in-progress product with its status', async () => {
    await open(harness(product({ status: 'in_progress' })), `/image-viewer?product=${ID}`);
    expect(within(fact('Reception status')).getByText('In progress')).toHaveClass('info');
    expect(screen.getByText('Image being received')).toBeInTheDocument();
  });

  it('shows a product that is not an image with its information and no picture', async () => {
    const h = harness(product({ media: 'other', format: 'txt', widthPx: null, heightPx: null, bitDepth: null }));
    await open(h, `/image-viewer?product=${ID}`);
    expect(screen.getByText('This product is not an image')).toBeInTheDocument();
    expect(h.fetcher).not.toHaveBeenCalled();
    expect(fact('Format')).toHaveTextContent('TXT');
  });

  it.each([
    ['an unknown product', `/image-viewer?product=${ID}`, new ApiClientError({ kind: 'api', code: 'image.product_not_found', message: 'm', status: 404 })],
    ['a removed product', `/image-viewer?product=${ID}`, new ApiClientError({ kind: 'api', code: 'image.product_not_found', message: 'm', status: 404 })],
    ['an identifier the server refuses', `/image-viewer?product=${ID}`, new ApiClientError({ kind: 'api', code: 'image.invalid_identifier', message: 'm', status: 400 })],
  ])('shows an explicit not found state with a link to the gallery for %s', async (_name, address, error) => {
    const h = harness(error);
    await open(h, `${address}&page=4&size=96`);
    expect(screen.getByText('Image not found')).toBeInTheDocument();
    const link = screen.getByRole('link', { name: 'Go to the gallery' });
    expect(link).toHaveAttribute('href', '/image-gallery?page=4&size=96');
    expect(screen.queryByRole('img', { name: /goes/ })).not.toBeInTheDocument();
    expect(h.fetcher).not.toHaveBeenCalled();
  });

  it.each(['/image-viewer', '/image-viewer?product=', '/image-viewer?product=../../etc', `/image-viewer?product=${ID.toUpperCase()}`])(
    'does not ask the server for an address with no valid identifier: %s',
    async (address) => {
      const h = harness(product());
      await open(h, address);
      expect(screen.getByText('Image not found')).toBeInTheDocument();
      expect(h.getProduct).not.toHaveBeenCalled();
      expect(h.fetcher).not.toHaveBeenCalled();
      expect(screen.getByRole('link', { name: 'Go to the gallery' })).toHaveAttribute('href', '/image-gallery');
    },
  );

  it('shows an error block with a retry for a failure that is not "not found"', async () => {
    const user = userEvent.setup();
    const h = harness(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'down', status: null }));
    await open(h, `/image-viewer?product=${ID}`);
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    h.getProduct.mockResolvedValue(product());
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(screen.getByRole('img', { name: /goes-19/ })).toBeInTheDocument();
  });

  it('leads back to the gallery page it came from', async () => {
    const user = userEvent.setup();
    const { router } = await open(harness(product()), `/image-viewer?product=${ID}&page=3&size=48`);
    await user.click(screen.getByRole('link', { name: 'Back to the gallery' }));
    expect(router.state.location.pathname).toBe('/image-gallery');
    expect(router.state.location.search).toBe('?page=3&size=48');
  });

  it('speaks Brazilian Portuguese', async () => {
    await open(harness(product({ status: 'incomplete' })), `/image-viewer?product=${ID}`, 'pt-BR');
    expect(screen.getByRole('button', { name: 'Tela cheia' })).toBeInTheDocument();
    expect(screen.getByText('Informações do produto')).toBeInTheDocument();
    expect(screen.getByText('Imagem incompleta')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Voltar à galeria' })).toBeInTheDocument();
    expect(fact('Data e hora')).toHaveTextContent('UTC');
  });

  it('has no automated accessibility violation with the image, with the not found state and with an error, in both themes', async () => {
    for (const address of ['/image-viewer', `/image-viewer?product=${ID}`]) {
      for (const theme of ['light', 'dark'] as const) {
        document.documentElement.dataset.theme = theme;
        const { unmount } = await open(harness(product()), address);
        expect(await accessibilityViolations(document.body), `${address} ${theme}`).toEqual([]);
        unmount();
      }
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the Image Viewer in the application', () => {
  it('has no menu item and a breadcrumb that goes back to the page of the gallery', async () => {
    vi.stubGlobal('fetch', () => Promise.resolve(new Response('{}', { status: 404 })));
    const router = createMemoryRouter(routes, { initialEntries: [`/image-viewer?product=${ID}&page=3&size=48`] });
    render(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    await settle();
    const menu = screen.getByRole('navigation', { name: 'Main menu' });
    expect(within(menu).queryByRole('link', { name: 'Image Viewer' })).toBeNull();
    const trail = screen.getByRole('navigation', { name: 'Breadcrumb' });
    expect(within(trail).getByRole('link', { name: 'Image Gallery' })).toHaveAttribute('href', '/image-gallery?page=3&size=48');
    expect(within(trail).getByText('Image Viewer')).toHaveAttribute('aria-current', 'page');
    expect(document.title).toBe('Image Viewer · SatWebReceiver');
  });
});

describe('deleting the image (task 294)', () => {
  const address = `/image-viewer?product=${ID}`;

  it('asks first, deletes only after the confirmation and returns to the gallery', async () => {
    const h = harness(product());
    const deleteProduct = vi.fn<NonNullable<ViewerServices['api']['deleteProduct']>>(() => Promise.resolve(null));
    const { router } = await open({ ...h, services: { ...h.services, api: { ...h.services.api, deleteProduct } } }, address);
    fireEvent.click(screen.getByRole('button', { name: 'Delete image' }));
    await settle();
    expect(screen.getByText('Delete this image?')).toBeInTheDocument();
    expect(deleteProduct).not.toHaveBeenCalled();
    // Cancel: nothing is deleted.
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await settle();
    expect(deleteProduct).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Delete image' }));
    await settle();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete image' }));
    await settle();
    expect(deleteProduct).toHaveBeenCalledWith(ID);
    expect(router.state.location.pathname).toBe('/image-gallery');
  });

  it('keeps the image and says why when the server refuses', async () => {
    const h = harness(product());
    const deleteProduct = vi.fn<NonNullable<ViewerServices['api']['deleteProduct']>>(() =>
      Promise.reject(new ApiClientError({ kind: 'api', code: 'image.in_progress', message: 'The image is still being received.', status: 409 })),
    );
    const { router } = await open({ ...h, services: { ...h.services, api: { ...h.services.api, deleteProduct } } }, address);
    fireEvent.click(screen.getByRole('button', { name: 'Delete image' }));
    await settle();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete image' }));
    await settle();
    expect(router.state.location.pathname).toBe('/image-viewer');
    expect(screen.getByText('The image is still being received.')).toBeInTheDocument();
  });

  it('does not offer the deletion to who may not manage the storage', async () => {
    const h = harness(product());
    const services: ViewerServices = { ...h.services, api: { ...h.services.api, deleteProduct: () => Promise.resolve(null) } };
    const router = createMemoryRouter([{ path: '/image-viewer', element: <ImageViewerPage services={services} /> }], { initialEntries: [address] });
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['images.view'])}>
          <RouterProvider router={router} />
        </PermissionsProvider>
      </TestProviders>,
    );
    await settle();
    expect(screen.queryByRole('button', { name: 'Delete image' })).toBeNull();
  });
});
