// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { MapLayer, MapOverlay, OverlayApi } from '../../api/overlay';
import type { ProductDetail } from '../../api/types';
import type { Language } from '../../i18n/language';
import type { InterfaceMode } from '../../shared/interfaceMode';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import viewerCss from '../../styles/components/viewer.css?raw';
import { ImageViewerPage, type ViewerServices } from './ImageViewerPage';
import {
  GRID_STEP_PARAM,
  LAYERS_PARAM,
  NO_LAYERS,
  readSelection,
  reasonKey,
  selectionKey,
  shownLayers,
  toggleLayer,
  writeSelection,
} from './mapLayers';

const ID = 'ab'.repeat(16);
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
const CREDIT = 'Natural Earth, public domain (naturalearthdata.com), 1:50 000 000, version 5.1.1';

function product(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: ID,
    satellite: 'goes-19',
    channel: '13',
    region: 'Full Disk',
    productType: 'image-abi',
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
    ...changes,
  };
}

/** Lines near the centre of a 5424-pixel disk, so they are in the area at the fitted view. */
const LINES: Readonly<Record<'borders' | 'states' | 'grid', MapLayer>> = {
  borders: {
    id: 'borders',
    lines: [
      [2700, 2700, 2800, 2750],
      [2900, 2900, 2950, 2990],
    ],
  },
  states: { id: 'states', lines: [[2650, 2600, 2750, 2700]] },
  grid: { id: 'grid', lines: [[2000, 2712, 3400, 2712]] },
};

/** The server's answer for the layers asked, with the lines above. */
const answerFor: OverlayApi = (id, layers, step) =>
  Promise.resolve({
    id,
    georeferenced: true,
    widthPx: 5424,
    heightPx: 5424,
    gridStepDegrees: step,
    credit: CREDIT,
    layers: layers.map((layer) => LINES[layer]),
  } satisfies MapOverlay);

const unreferenced =
  (reason: string): OverlayApi =>
  (id) =>
    Promise.resolve({ id, georeferenced: false, reason, credit: CREDIT, layers: [] } satisfies MapOverlay);

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

/** What the canvas was asked to draw: every stroke with its style, in order. */
const strokes: { style: string; width: number }[] = [];
/** `strokes.length` at each `clearRect`: where each drawing starts. */
const clears: number[] = [];
const getContext = vi.fn(() => {
  const context = {
    lineWidth: 1,
    strokeStyle: '',
    globalAlpha: 1,
    lineJoin: 'miter',
    lineCap: 'butt',
    setTransform: vi.fn(),
    clearRect: vi.fn(() => {
      clears.push(strokes.length);
    }),
    beginPath: vi.fn(),
    moveTo: vi.fn(),
    lineTo: vi.fn(),
    setLineDash: vi.fn(),
    stroke: () => {
      strokes.push({ style: context.strokeStyle, width: context.lineWidth });
    },
  };
  return context;
});

interface Options {
  readonly found?: ProductDetail;
  /** `null`: the application offers no service for the lines. */
  readonly overlay?: OverlayApi | null;
  readonly address?: string;
  readonly language?: Language;
  readonly mode?: InterfaceMode;
}

async function open({ found = product(), overlay = answerFor, address = `/image-viewer?product=${ID}`, language, mode = 'simple' }: Options = {}) {
  const getOverlay = vi.fn<OverlayApi>(overlay ?? answerFor);
  const services: ViewerServices = {
    api: {
      getProduct: () => Promise.resolve(found),
      getProductNeighbors: () => Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
      getTilesManifest: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      ...(overlay === null ? {} : { getOverlay }),
    },
    fetcher: () => Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/png' } })),
    retryDelayMs: 0,
  };
  const router = createMemoryRouter([{ path: '/image-viewer', element: <ImageViewerPage services={services} /> }], { initialEntries: [address] });
  const rendered = render(
    <TestProviders language={language} mode={mode}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  const user = userEvent.setup();
  return { router, getOverlay, user, ...rendered };
}

const card = () => screen.getByRole('heading', { level: 2, name: /Map layers|Camadas de mapa/ }).closest('section') as HTMLElement;
const switchOf = (name: string) => within(card()).getByRole('switch', { name: new RegExp(name) });
const canvas = () => document.querySelector('canvas.viewer-map');
const search = (router: { state: { location: { search: string } } }) => new URLSearchParams(router.state.location.search);

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 600));
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(getContext as never);
  strokes.length = 0;
  clears.length = 0;
  getContext.mockClear();
});

afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the map layers in the address', () => {
  it('are read from `layers` and `gridStep`, ignoring what is not a layer or not an offered spacing', () => {
    expect(readSelection(null, null)).toEqual(NO_LAYERS);
    expect(readSelection('grid,borders', '15')).toEqual({ layers: ['borders', 'grid'], gridStep: 15 });
    expect(readSelection('states,rivers,,states', '7')).toEqual({ layers: ['states'], gridStep: 10 });
    expect(readSelection('', 'x')).toEqual(NO_LAYERS);
    expect(readSelection('borders', '31')).toEqual({ layers: ['borders'], gridStep: 10 });
  });

  it('are written in the same style, with the defaults left out, and nothing else of the address touched', () => {
    const base = new URLSearchParams('product=abc&page=2');
    expect(writeSelection(base, NO_LAYERS).toString()).toBe('product=abc&page=2');
    expect(writeSelection(base, { layers: ['grid', 'borders'], gridStep: 10 }).toString()).toBe('product=abc&page=2&layers=borders%2Cgrid');
    expect(writeSelection(base, { layers: ['states'], gridStep: 5 }).toString()).toBe('product=abc&page=2&layers=states&gridStep=5');
    const on = writeSelection(base, { layers: ['states'], gridStep: 5 });
    expect(writeSelection(on, NO_LAYERS).toString()).toBe('product=abc&page=2');
  });

  it('turn a layer on and off, keeping the order of the server', () => {
    const one = toggleLayer(NO_LAYERS, 'grid', true);
    expect(toggleLayer(one, 'borders', true).layers).toEqual(['borders', 'grid']);
    expect(toggleLayer(one, 'grid', false).layers).toEqual([]);
  });

  it('are cached by set of layers, and by spacing only where the graticule is in the set', () => {
    expect(selectionKey(NO_LAYERS)).toBeNull();
    expect(selectionKey({ layers: ['borders'], gridStep: 5 })).toBe('borders|10');
    expect(selectionKey({ layers: ['states', 'borders'], gridStep: 30 })).toBe('borders,states|10');
    expect(selectionKey({ layers: ['grid', 'borders'], gridStep: 30 })).toBe('borders,grid|30');
  });

  it('show only what is on now: not a layer turned off, not a graticule of another spacing', () => {
    const overlay: MapOverlay = {
      id: ID,
      georeferenced: true,
      widthPx: 10,
      heightPx: 10,
      gridStepDegrees: 10,
      credit: CREDIT,
      layers: [LINES.borders, LINES.grid],
    };
    expect(shownLayers(overlay, { layers: ['borders', 'grid'], gridStep: 10 }).map((layer) => layer.id)).toEqual(['borders', 'grid']);
    expect(shownLayers(overlay, { layers: ['grid'], gridStep: 10 }).map((layer) => layer.id)).toEqual(['grid']);
    expect(shownLayers(overlay, { layers: ['borders', 'grid'], gridStep: 5 }).map((layer) => layer.id)).toEqual(['borders']);
    expect(shownLayers(null, { layers: ['borders'], gridStep: 10 })).toEqual([]);
    expect(shownLayers({ id: ID, georeferenced: false, reason: 'r', credit: CREDIT, layers: [] }, { layers: ['borders'], gridStep: 10 })).toEqual([]);
  });

  it('translate the reasons the server gives and leave an unknown one to be shown as written', () => {
    expect(reasonKey('the image has no navigation record')).toBe('viewer.map.reason.noRecord');
    expect(reasonKey('a step of the version moved its pixels (crop, rotation or flip)')).toBe('viewer.inherited.reason.moved');
    expect(reasonKey('no source of the version is georeferenced')).toBe('viewer.inherited.reason.noNavigation');
    expect(reasonKey('something new')).toBeNull();
  });
});

describe('the map layers control of the viewer', () => {
  it('starts with every layer off, asks the server for nothing and draws nothing', async () => {
    const { getOverlay } = await open();
    for (const name of ['Borders and coastlines', 'States and provinces', 'Graticule']) {
      expect(switchOf(name)).not.toBeChecked();
      expect(switchOf(name)).toBeEnabled();
    }
    expect(getOverlay).not.toHaveBeenCalled();
    expect(canvas()).toBeNull();
    expect(screen.queryByText(/Map data:/)).toBeNull();
    // What the lines are, said once and honestly.
    expect(within(card()).getByText(/not a measurement/)).toBeInTheDocument();
  });

  it('turning a layer on asks for it once, draws the lines and shows the credit, and writes it in the address', async () => {
    const { getOverlay, user, router } = await open();
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    expect(getOverlay).toHaveBeenCalledTimes(1);
    expect(getOverlay).toHaveBeenCalledWith(ID, ['borders'], 10, { signal: expect.any(AbortSignal) as AbortSignal });
    expect(switchOf('Borders and coastlines')).toBeChecked();
    expect(canvas()).not.toBeNull();
    expect(within(card()).getByText(`Map data: ${CREDIT}`)).toBeInTheDocument();
    expect(search(router).get(LAYERS_PARAM)).toBe('borders');
    expect(search(router).has(GRID_STEP_PARAM)).toBe(false);
    expect(search(router).get('product')).toBe(ID);
    // The canvas is drawn at the next frame: a halo then the line, in the colours of the tokens.
    await waitFor(() => {
      expect(strokes.length).toBeGreaterThan(0);
    });
    expect(strokes.map((stroke) => stroke.style)).toEqual(['#0B0E14', '#FFFFFF']);
  });

  it('keeps the lines out of the picture: the canvas is a separate element over it that takes no pointer', async () => {
    const { user } = await open();
    await user.click(switchOf('States and provinces'));
    await settle();
    const lines = canvas();
    expect(lines).toHaveAttribute('aria-hidden', 'true');
    const stage = lines?.closest('.viewer-stage');
    expect(stage).not.toBeNull();
    // Not inside the layer of the picture, so nothing of it is in the image or in what is downloaded.
    expect(lines?.closest('.viewer-layer')).toBeNull();
    expect(viewerCss).toMatch(/\.viewer-map\s*\{[^}]*pointer-events:\s*none/);
  });

  it('turns off without asking again, and on again from memory', async () => {
    const { getOverlay, user, router } = await open();
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    expect(canvas()).toBeNull();
    expect(screen.queryByText(/Map data:/)).toBeNull();
    expect(search(router).has(LAYERS_PARAM)).toBe(false);
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    expect(canvas()).not.toBeNull();
    expect(getOverlay).toHaveBeenCalledTimes(1);
  });

  it('asks again for another set of layers, and draws only the ones that are on', async () => {
    const { getOverlay, user, router } = await open();
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    await user.click(switchOf('Graticule'));
    await settle();
    expect(getOverlay).toHaveBeenCalledTimes(2);
    expect(getOverlay).toHaveBeenLastCalledWith(ID, ['borders', 'grid'], 10, expect.anything());
    expect(search(router).get(LAYERS_PARAM)).toBe('borders,grid');
    strokes.length = 0;
    clears.length = 0;
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    // Graticule alone is the set already asked for: nothing new; the borders are no longer drawn.
    // The last complete drawing (from the last clear) is the graticule alone: a halo, then the line.
    // Waiting for it, not for the first stroke, ignores a redraw still in flight.
    await waitFor(() => {
      expect(strokes.slice(clears.at(-1) ?? 0).map((stroke) => stroke.style)).toEqual(['#0B0E14', '#8FD3FF']);
    });
  });

  it('is in the address, so a reload restores the layers and the spacing', async () => {
    const { getOverlay } = await open({ address: `/image-viewer?product=${ID}&layers=borders,grid&gridStep=15`, mode: 'advanced' });
    expect(switchOf('Borders and coastlines')).toBeChecked();
    expect(switchOf('States and provinces')).not.toBeChecked();
    expect(switchOf('Graticule')).toBeChecked();
    expect(screen.getByRole('combobox', { name: 'Graticule spacing' })).toHaveValue('15');
    expect(getOverlay).toHaveBeenCalledTimes(1);
    expect(getOverlay).toHaveBeenCalledWith(ID, ['borders', 'grid'], 15, expect.anything());
    expect(canvas()).not.toBeNull();
  });

  it('follows the back and forward buttons', async () => {
    const { user, router } = await open();
    await user.click(switchOf('States and provinces'));
    await settle();
    expect(canvas()).not.toBeNull();
    await act(async () => {
      await router.navigate(-1);
    });
    await settle();
    expect(switchOf('States and provinces')).not.toBeChecked();
    expect(canvas()).toBeNull();
    await act(async () => {
      await router.navigate(1);
    });
    await settle();
    expect(switchOf('States and provinces')).toBeChecked();
    expect(canvas()).not.toBeNull();
  });

  it('offers the graticule spacing in the Advanced mode only, and says where it is in the Simple mode', async () => {
    const simple = await open();
    expect(screen.queryByRole('combobox', { name: 'Graticule spacing' })).toBeNull();
    expect(screen.getByText('The spacing of the graticule can be changed in the Advanced mode.')).toBeInTheDocument();
    simple.unmount();
    const advanced = await open({ mode: 'advanced', address: `/image-viewer?product=${ID}&layers=grid` });
    const select = screen.getByRole('combobox', { name: 'Graticule spacing' });
    expect([...select.querySelectorAll('option')].map((option) => option.value)).toEqual(['5', '10', '15', '30']);
    await advanced.user.selectOptions(select, '5');
    await settle();
    expect(search(advanced.router).get(GRID_STEP_PARAM)).toBe('5');
    expect(advanced.getOverlay).toHaveBeenLastCalledWith(ID, ['grid'], 5, expect.anything());
    await advanced.user.selectOptions(select, '10');
    await settle();
    expect(search(advanced.router).has(GRID_STEP_PARAM)).toBe(false);
  });

  it('says why an image without navigation has no map layers: switches off and disabled, nothing drawn, no credit', async () => {
    const { user, getOverlay } = await open({
      overlay: unreferenced('the image has no navigation record'),
      address: `/image-viewer?product=${ID}&layers=borders`,
    });
    expect(getOverlay).toHaveBeenCalledTimes(1);
    expect(within(card()).getByText('Map layers are not available for this image')).toBeInTheDocument();
    expect(within(card()).getByText('The image has no navigation record, so the map cannot be placed on it.')).toBeInTheDocument();
    for (const name of ['Borders and coastlines', 'States and provinces', 'Graticule']) {
      expect(switchOf(name)).toBeDisabled();
      expect(switchOf(name)).not.toBeChecked();
    }
    expect(canvas()).toBeNull();
    expect(screen.queryByText(/Map data:/)).toBeNull();
    await user.click(switchOf('Borders and coastlines'));
    expect(getOverlay).toHaveBeenCalledTimes(1);
  });

  it('shows a reason this interface does not know as the server wrote it', async () => {
    await open({ overlay: unreferenced('the sky is falling'), address: `/image-viewer?product=${ID}&layers=grid` });
    expect(within(card()).getByText('The map cannot be placed on this image: the sky is falling')).toBeInTheDocument();
    expect(switchOf('Graticule')).toBeDisabled();
  });

  it('asks the server for the layers of a derived version, which says why when it inherits no navigation', async () => {
    const { getOverlay } = await open({
      found: product({ derivedFrom: 'cd'.repeat(16) }),
      overlay: unreferenced('the sources of the version are no longer stored'),
      address: `/image-viewer?product=${ID}&layers=borders`,
    });
    expect(getOverlay).toHaveBeenCalledTimes(1);
    expect(within(card()).getByText('The received images this version was made from are no longer stored.')).toBeInTheDocument();
    expect(switchOf('Borders and coastlines')).toBeDisabled();
    expect(canvas()).toBeNull();
  });

  it('shows the error with a retry, and draws once the retry succeeds', async () => {
    let calls = 0;
    const flaky: OverlayApi = (id, layers, step, options) => {
      calls += 1;
      return calls === 1
        ? Promise.reject(new ApiClientError({ kind: 'api', code: 'api.internal', message: 'boom', status: 500, requestId: 'REQ1' }))
        : answerFor(id, layers, step, options);
    };
    const { user, getOverlay } = await open({ overlay: flaky });
    await user.click(switchOf('Borders and coastlines'));
    await settle();
    expect(within(card()).getByText('The data could not be loaded')).toBeInTheDocument();
    expect(canvas()).toBeNull();
    // The switch stays on, so what was asked is not lost.
    expect(switchOf('Borders and coastlines')).toBeChecked();
    await user.click(within(card()).getByRole('button', { name: 'Try again' }));
    await settle();
    expect(getOverlay).toHaveBeenCalledTimes(2);
    expect(within(card()).queryByText('The data could not be loaded')).toBeNull();
    expect(canvas()).not.toBeNull();
  });

  it('says it is loading while the lines are on their way', async () => {
    let release: (overlay: MapOverlay) => void = () => undefined;
    const slow: OverlayApi = () =>
      new Promise<MapOverlay>((resolve) => {
        release = resolve;
      });
    const { user } = await open({ overlay: slow });
    await user.click(switchOf('Graticule'));
    expect(within(card()).getByRole('status')).toHaveTextContent('Loading the map lines…');
    expect(canvas()).toBeNull();
    await act(async () => {
      release({ id: ID, georeferenced: true, widthPx: 5424, heightPx: 5424, gridStepDegrees: 10, credit: CREDIT, layers: [LINES.grid] });
      await Promise.resolve();
    });
    await settle();
    expect(within(card()).queryByText('Loading the map lines…')).toBeNull();
    expect(canvas()).not.toBeNull();
  });

  it('offers nothing for a product that is not an image, or when the service is absent', async () => {
    const other = await open({ found: product({ media: 'other', format: 'txt' }) });
    expect(screen.queryByRole('heading', { name: 'Map layers' })).toBeNull();
    other.unmount();
    await open({ overlay: null });
    expect(screen.queryByRole('heading', { name: 'Map layers' })).toBeNull();
  });

  it('is in Brazilian Portuguese', async () => {
    const { user } = await open({ language: 'pt-BR' });
    expect(screen.getByRole('heading', { level: 2, name: 'Camadas de mapa' })).toBeInTheDocument();
    await user.click(within(card()).getByRole('switch', { name: /Fronteiras e costas/ }));
    await settle();
    expect(within(card()).getByText(`Dados do mapa: ${CREDIT}`)).toBeInTheDocument();
    expect(within(card()).getByRole('switch', { name: /Estados e províncias/ })).toBeInTheDocument();
    expect(within(card()).getByRole('switch', { name: /Grade de coordenadas/ })).toBeInTheDocument();
  });

  it('says the reason in Brazilian Portuguese', async () => {
    await open({
      language: 'pt-BR',
      overlay: unreferenced('the image has no navigation record'),
      address: `/image-viewer?product=${ID}&layers=borders`,
    });
    expect(within(card()).getByText('A imagem não tem registro de navegação, então o mapa não pode ser colocado sobre ela.')).toBeInTheDocument();
  });

  it('has no accessibility violation, off, on and unavailable', async () => {
    const { user, container } = await open({ mode: 'advanced' });
    expect(await accessibilityViolations(card())).toEqual([]);
    await user.click(switchOf('Graticule'));
    await settle();
    expect(await accessibilityViolations(card())).toEqual([]);
    expect(await accessibilityViolations(container)).toEqual([]);
    const refused = await open({ overlay: unreferenced('the image has no navigation record'), address: `/image-viewer?product=${ID}&layers=grid` });
    expect(await accessibilityViolations(refused.container)).toEqual([]);
  });

  it('is reached by keyboard: the switches take the focus in order and Space turns one on', async () => {
    const { user, getOverlay } = await open();
    switchOf('Borders and coastlines').focus();
    await user.keyboard(' ');
    await settle();
    expect(switchOf('Borders and coastlines')).toBeChecked();
    await user.tab();
    expect(switchOf('States and provinces')).toHaveFocus();
    expect(getOverlay).toHaveBeenCalledTimes(1);
  });
});
