// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Map layers and values under the cursor of a derived version (task 292): the readout names the source channel its
 * value comes from and converts the source count with that channel's calibration; the map layers card draws with the
 * navigation the server says the version inherits and names its source; a version that inherits nothing says why.
 */
import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { EnhancementVersion } from '../../api/enhancement';
import { ApiClientError } from '../../api/errors';
import { isInheritedSources, isProductMetadata, isProductPixel } from '../../api/guards';
import { isMapOverlay, type MapOverlay, type OverlayApi } from '../../api/overlay';
import type { ColourPixel, InheritedSources, ProductCalibration, ProductDetail, ProductMetadata, ProductPixel } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageViewerPage, type ViewerServices } from './ImageViewerPage';
import { PixelReadout, POINTER_SETTLE_MS, type PixelApi } from './PixelReadout';
import { createPointerStore } from './pointerStore';

const ID = 'ab'.repeat(16);
const VISIBLE = 'c2'.repeat(16);
const INFRARED = 'd3'.repeat(16);
const CREDIT = 'Natural Earth, public domain (naturalearthdata.com), 1:50 000 000, version 5.1.1';

/** Channel 13 of GOES-19 at its ends, a straight line between (as in the readout tests of task 244). */
function calibration(changes: Partial<ProductCalibration> = {}): ProductCalibration {
  const values = Array.from({ length: 256 }, (_, count) => 340.3495 + ((89.62 - 340.3495) * count) / 255);
  return {
    quantity: 'brightness_temperature',
    name: 'toa_brightness_temperature',
    unit: 'K',
    bitsPerPixel: 8,
    direction: 'decreasing',
    minValue: 89.62,
    maxValue: 340.3495,
    fillCount: 0,
    values,
    ...changes,
  };
}

/** What a false colour of channels 2 and 13 inherits: the map from channel 2, the values from channel 13. */
const FALSE_COLOUR: InheritedSources = {
  navigationFrom: { id: VISIBLE, role: 'red', channel: '2' },
  valuesFrom: { id: INFRARED, role: 'green', channel: '13', calibration: calibration() },
};

const NOTHING: InheritedSources = {
  navigationReason: 'a step of the version moved its pixels (crop, rotation or flip)',
  valuesReason: 'a step of the version moved its pixels (crop, rotation or flip)',
};

/** The colour of a pixel of the false colour, with the infrared source pixel under it and its ground point. */
const colourAt = (x: number, y: number): ColourPixel => ({
  id: ID,
  x,
  y,
  received: true,
  channels: 3,
  color: [40, 90, 200],
  location: { onDisk: true, latitude: -12.0464, longitude: -77.0428 },
  source: { id: INFRARED, role: 'green', channel: '13', x: Math.floor(x / 4), y: Math.floor(y / 4), count: 200, received: true },
});

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

const afterSettle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, POINTER_SETTLE_MS + 40));
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
  });

const row = (label: string): HTMLElement => screen.getByText(label, { selector: 'dt' }).nextElementSibling as HTMLElement;

function showReadout(answer: (x: number, y: number) => ProductPixel, inherited: InheritedSources, colour = true, language?: 'pt-BR') {
  const getProductPixel = vi.fn<PixelApi['getProductPixel']>((_id, x, y) => Promise.resolve(answer(x, y)));
  const pointer = createPointerStore();
  const view = render(
    <TestProviders language={language}>
      <PixelReadout id={ID} api={{ getProductPixel }} calibration={null} colour={colour} inherited={inherited} pointer={pointer} />
    </TestProviders>,
  );
  return { pointer, getProductPixel, ...view };
}

describe('the readout of a derived version', () => {
  it('shows the colour, then the infrared count and temperature of the source pixel, naming the channel', async () => {
    const { pointer } = showReadout(colourAt, FALSE_COLOUR);
    act(() => {
      pointer.set({ x: 155, y: 81 });
    });
    await afterSettle();
    expect(row('Colour')).toHaveTextContent('#285ac8');
    expect(row('Source pixel')).toHaveTextContent('channel 13, column 38, line 20');
    expect(row('Count')).toHaveTextContent('200');
    // 340.3495 + (89.62 - 340.3495) * 200 / 255 = 143.70 K, -129.45 °C.
    expect(row('Brightness temperature')).toHaveTextContent('143.70 K');
    expect(row('Temperature in Celsius')).toHaveTextContent('-129.45 °C');
    expect(row('Latitude')).toHaveTextContent('12.046° S');
    expect(screen.getByText(/The value is the count of the pixel of channel 13 at the same place/)).toBeInTheDocument();
    expect(screen.getByText(/in the navigation of channel 2, one of the received images this version was made from/)).toBeInTheDocument();
    expect(screen.queryByText(/from its navigation headers/)).toBeNull();
  });

  it('reads the source of a grayscale version without showing the count of the version itself', async () => {
    const { pointer } = showReadout(
      (x, y) => ({ id: ID, x, y, count: 12, received: true, source: { id: INFRARED, role: '', channel: '13', x, y, count: 60, received: false } }),
      { valuesFrom: { id: INFRARED, role: '', channel: '13', calibration: calibration() }, navigationReason: 'no source of the version is georeferenced' },
      false,
    );
    act(() => {
      pointer.set({ x: 3, y: 4 });
    });
    await afterSettle();
    expect(screen.getAllByText('Count', { selector: 'dt' })).toHaveLength(1);
    expect(row('Count')).toHaveTextContent('60');
    // The source line was not received: no measurement.
    expect(row('Brightness temperature')).toHaveTextContent(/Not received/);
    expect(screen.queryByText('Latitude', { selector: 'dt' })).toBeNull();
  });

  it('says why a version has no value, translated', async () => {
    const { pointer } = showReadout((x, y) => ({ id: ID, x, y, received: true, channels: 3, color: [40, 90, 200] }), NOTHING);
    act(() => {
      pointer.set({ x: 1, y: 1 });
    });
    await afterSettle();
    expect(screen.getByText(/No physical value: A step of this version moved its pixels \(crop, rotation or flip\)/)).toBeInTheDocument();
    expect(screen.queryByText('Source pixel', { selector: 'dt' })).toBeNull();
  });

  it('is in Brazilian Portuguese', async () => {
    const { pointer } = showReadout(colourAt, FALSE_COLOUR, true, 'pt-BR');
    act(() => {
      pointer.set({ x: 155, y: 81 });
    });
    await afterSettle();
    expect(row('Pixel da fonte')).toHaveTextContent('canal 13, coluna 38, linha 20');
    expect(screen.getByText(/O valor é a contagem do pixel do canal 13 no mesmo lugar/)).toBeInTheDocument();
  });

  it('has no accessibility violation', async () => {
    const { pointer, container } = showReadout(colourAt, FALSE_COLOUR);
    act(() => {
      pointer.set({ x: 155, y: 81 });
    });
    await afterSettle();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('the guards of what a derived version inherits', () => {
  it('accept the shapes the server sends', () => {
    expect(isInheritedSources(FALSE_COLOUR)).toBe(true);
    expect(isInheritedSources(NOTHING)).toBe(true);
    expect(isInheritedSources({})).toBe(true);
    expect(isProductPixel(colourAt(4, 4))).toBe(true);
    const overlay: MapOverlay = {
      id: ID,
      georeferenced: true,
      widthPx: 10,
      heightPx: 10,
      gridStepDegrees: 10,
      credit: CREDIT,
      layers: [],
      navigationFrom: { id: VISIBLE, role: 'red', channel: '2' },
    };
    expect(isMapOverlay(overlay)).toBe(true);
  });

  it('refuse a source without its calibration, a source pixel without a count and a source that is not one', () => {
    expect(isInheritedSources({ valuesFrom: { id: INFRARED, role: '', channel: '13' } })).toBe(false);
    expect(isInheritedSources({ navigationFrom: { id: VISIBLE, channel: '2' } })).toBe(false);
    expect(isInheritedSources({ navigationReason: 7 })).toBe(false);
    expect(isProductPixel({ ...colourAt(4, 4), source: { id: INFRARED, role: '', channel: '13', x: 1, y: 1, received: true } })).toBe(false);
    expect(isProductPixel({ ...colourAt(4, 4), source: { id: INFRARED, role: '', channel: '13', x: 1, y: 1, count: 256, received: true } })).toBe(false);
    expect(
      isMapOverlay({ id: ID, georeferenced: true, widthPx: 1, heightPx: 1, gridStepDegrees: 10, credit: CREDIT, layers: [], navigationFrom: 'x' }),
    ).toBe(false);
  });
});

// ---- the screen ----------------------------------------------------------------------------------

function product(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: ID,
    satellite: 'goes-19',
    channel: null,
    region: 'Full Disk',
    productType: 'enhanced',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:05:00.000Z',
    timeFromReception: false,
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 8,
    reception: 'goes19',
    sizeBytes: 29_400_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    derivedFrom: VISIBLE,
    ...changes,
  };
}

function metadata(inherited: InheritedSources): ProductMetadata {
  return {
    id: ID,
    product: {
      satellite: 'goes-19', channel: null, region: 'Full Disk', productType: 'enhanced', format: 'png', status: 'complete',
      time: '2026-11-14T12:05:00.000Z', timeFromReception: false, widthPx: 5424, heightPx: 5424, bitDepth: 8,
    },
    file: { format: 'png', sizeBytes: 1, checksum: 'c', checksumAlgorithm: 'sha256', path: null, storedAt: '2026-11-14T12:05:00.000Z' },
    reception: { reception: null, status: 'complete', plugin: 'goes-hrit' },
    sourceHeaders: [],
    derivedVersions: [],
    calibration: null,
    navigation: null,
    inherited,
  };
}

const colourVersion: EnhancementVersion = {
  id: ID,
  kind: 'enhanced',
  widthPx: 5424,
  heightPx: 5424,
  bitDepth: 8,
  channels: 3,
  sizeBytes: 1000,
  createdAt: '2026-11-19T12:30:00Z',
  fileName: 'x.png',
  checksum: 'c'.repeat(64),
  checksumAlgorithm: 'sha256',
  chain: null,
  digest: 'abcd1234',
  available: true,
};

const answerFor: OverlayApi = (id, layers, step) =>
  Promise.resolve({
    id,
    georeferenced: true,
    widthPx: 5424,
    heightPx: 5424,
    gridStepDegrees: step,
    credit: CREDIT,
    layers: layers.map((layer) => ({ id: layer, lines: [[2700, 2700, 2800, 2750]] })),
    navigationFrom: { id: VISIBLE, role: 'red', channel: '2' },
  } satisfies MapOverlay);

async function openViewer(inherited: InheritedSources) {
  const getOverlay = vi.fn<OverlayApi>(answerFor);
  const getProductMetadata = vi.fn(() => Promise.resolve(metadata(inherited)));
  const getProductPixel = vi.fn<PixelApi['getProductPixel']>((_id, x, y) => Promise.resolve(colourAt(x, y)));
  const services: ViewerServices = {
    api: {
      getProduct: () => Promise.resolve(product()),
      getProductNeighbors: () => Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
      getTilesManifest: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      getEnhancements: () => Promise.resolve({ items: [colourVersion], maxVersions: 100 }),
      getOverlay,
      getProductMetadata,
      getProductPixel,
    },
    fetcher: () => Promise.resolve(new Response(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]), { headers: { 'Content-Type': 'image/png' } })),
    retryDelayMs: 0,
  };
  const router = createMemoryRouter([{ path: '/image-viewer', element: <ImageViewerPage services={services} /> }], {
    initialEntries: [`/image-viewer?product=${ID}`],
  });
  render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return { getOverlay, user: userEvent.setup() };
}

const mapCard = () => screen.getByRole('heading', { level: 2, name: 'Map layers' }).closest('section') as HTMLElement;
const switchOf = (name: string) => within(mapCard()).getByRole('switch', { name: new RegExp(name) });

describe('the Image Viewer of a false colour', () => {
  beforeEach(() => {
    let next = 0;
    Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
    Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(800);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600);
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 600));
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(
      (() => ({
        setTransform: vi.fn(),
        clearRect: vi.fn(),
        beginPath: vi.fn(),
        moveTo: vi.fn(),
        lineTo: vi.fn(),
        setLineDash: vi.fn(),
        stroke: vi.fn(),
      })) as never,
    );
  });

  afterEach(() => {
    vi.restoreAllMocks();
    Reflect.deleteProperty(URL, 'createObjectURL');
    Reflect.deleteProperty(URL, 'revokeObjectURL');
  });

  it('shows the map layers drawn with the navigation of a source, named, and offers the value under the cursor', async () => {
    const { getOverlay, user } = await openViewer(FALSE_COLOUR);
    expect(screen.getByRole('heading', { level: 2, name: 'Value under the cursor' })).toBeInTheDocument();
    expect(switchOf('Borders and coastlines')).toBeEnabled();
    expect(getOverlay).not.toHaveBeenCalled();
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    expect(getOverlay).toHaveBeenCalledWith(ID, ['borders'], 10, expect.anything());
    expect(document.querySelector('canvas.viewer-map')).not.toBeNull();
    expect(within(mapCard()).getByText(/Placed with the navigation of channel 2/)).toBeInTheDocument();
  });

  it('says why a version inherits no navigation, without asking the server', async () => {
    const { getOverlay } = await openViewer(NOTHING);
    expect(within(mapCard()).getByText(/A step of this version moved its pixels/)).toBeInTheDocument();
    expect(switchOf('Borders and coastlines')).toBeDisabled();
    expect(getOverlay).not.toHaveBeenCalled();
  });

  it('keeps a metadata answer valid with and without what it inherits', () => {
    expect(isProductMetadata(metadata(FALSE_COLOUR))).toBe(true);
    expect(isProductMetadata(metadata(NOTHING))).toBe(true);
    expect(isProductMetadata({ ...metadata(FALSE_COLOUR), inherited: { valuesFrom: 3 } })).toBe(false);
  });
});
