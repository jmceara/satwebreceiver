// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isPixelLocation, isProductCalibration, isProductMetadata, isProductNavigation, isProductPixel } from '../../api/guards';
import type { ColourPixel, PixelLocation, ProductCalibration, ProductDetail, ProductNavigation, ProductPixel } from '../../api/types';
import { pixelAtPoint } from '../../components/viewTransform';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageViewerPage, type ViewerServices } from './ImageViewerPage';
import { PixelReadout, POINTER_SETTLE_MS, type PixelApi } from './PixelReadout';
import { createPointerStore } from './pointerStore';
import { CELSIUS_OFFSET, isKelvin, toCelsius, unitLabel, valueDigits, valueOfCount } from './pixelValue';

const ID = 'ab'.repeat(16);

/**
 * A calibration of the shape of `calibration` in `GET /api/v1/products/{id}/metadata`. Synthetic: the
 * ends are those of channel 13 of GOES-19 (255 is 89.62 K, 0 is 340.3495 K), the middle is a straight
 * line (the real table is checked against the server in `crates/swr-image`).
 */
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

const pixel = (x: number, y: number, count: number, received = true): ProductPixel => ({ id: ID, x, y, count, received });

const colourPixel = (x: number, y: number, color: readonly number[], received = true): ColourPixel => ({
  id: ID,
  x,
  y,
  received,
  channels: color.length === 4 ? 4 : 3,
  color,
});

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

/** Waits for the pointer to settle and the answer to arrive. */
const afterSettle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, POINTER_SETTLE_MS + 40));
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
  });

function show(api: PixelApi, calibrationOf: ProductCalibration | null, language?: 'pt-BR') {
  const pointer = createPointerStore();
  const view = render(
    <TestProviders language={language}>
      <PixelReadout id={ID} api={api} calibration={calibrationOf} pointer={pointer} />
    </TestProviders>,
  );
  return { pointer, ...view };
}

function api(answer: (x: number, y: number) => Promise<ProductPixel>) {
  const getProductPixel = vi.fn<PixelApi['getProductPixel']>((_id, x, y) => answer(x, y));
  return { api: { getProductPixel } satisfies PixelApi, getProductPixel };
}

const row = (label: string): HTMLElement => {
  const term = screen.getByText(label, { selector: 'dt' });
  return term.nextElementSibling as HTMLElement;
};

describe('the value of a count', () => {
  it('is the entry of the table, none where the product defines none, none for a count that is not one', () => {
    const c = calibration({ values: [1.5, null, 3] });
    expect(valueOfCount(c, 0)).toBe(1.5);
    expect(valueOfCount(c, 1)).toBeNull();
    expect(valueOfCount(c, 2)).toBe(3);
    expect(valueOfCount(c, 3)).toBeNull();
    expect(valueOfCount(c, -1)).toBeNull();
    expect(valueOfCount(c, 0.5)).toBeNull();
  });

  it('is in kelvin only for the unit K, and kelvin become Celsius by 273.15', () => {
    expect(isKelvin(calibration())).toBe(true);
    expect(isKelvin(calibration({ unit: 'mm' }))).toBe(false);
    expect(isKelvin(calibration({ unit: 'k' }))).toBe(false);
    expect(CELSIUS_OFFSET).toBe(273.15);
    expect(toCelsius(273.15)).toBeCloseTo(0, 9);
    expect(toCelsius(89.62)).toBeCloseTo(-183.53, 9);
    expect(toCelsius(340.3495)).toBeCloseTo(67.1995, 9);
  });

  it('writes an unitless value without a unit and gives a reflectance four decimals', () => {
    expect(unitLabel(calibration({ unit: '1' }))).toBe('');
    expect(unitLabel(calibration({ unit: 'mm' }))).toBe('mm');
    expect(valueDigits(calibration())).toBe(2);
    expect(valueDigits(calibration({ quantity: 'reflectance_factor', unit: '1' }))).toBe(4);
    expect(valueDigits(calibration({ quantity: 'other', unit: '1' }))).toBe(4);
  });
});

describe('the pixel under the pointer', () => {
  it('is the inverse of the transform of the picture: the centre, the corners and what is outside', () => {
    const image = { width: 100, height: 50 };
    // Fitted, not moved: the centre of the area is the centre of the image.
    expect(pixelAtPoint({ scale: 1, x: 0, y: 0 }, { x: 0, y: 0 }, image)).toEqual({ x: 50, y: 25 });
    expect(pixelAtPoint({ scale: 1, x: 0, y: 0 }, { x: -50, y: -25 }, image)).toEqual({ x: 0, y: 0 });
    expect(pixelAtPoint({ scale: 1, x: 0, y: 0 }, { x: 49.9, y: 24.9 }, image)).toEqual({ x: 99, y: 49 });
    expect(pixelAtPoint({ scale: 1, x: 0, y: 0 }, { x: 50, y: 0 }, image)).toBeNull();
    expect(pixelAtPoint({ scale: 1, x: 0, y: 0 }, { x: -50.1, y: 0 }, image)).toBeNull();
    // Zoomed to 400 % and moved: four screen pixels for one pixel of the image.
    const zoomed = { scale: 4, x: 40, y: -20 };
    expect(pixelAtPoint(zoomed, { x: 40, y: -20 }, image)).toEqual({ x: 50, y: 25 });
    expect(pixelAtPoint(zoomed, { x: 40 + 4, y: -20 }, image)).toEqual({ x: 51, y: 25 });
    expect(pixelAtPoint(zoomed, { x: 40 + 3.9, y: -20 }, image)).toEqual({ x: 50, y: 25 });
    expect(pixelAtPoint(zoomed, { x: 40 - 0.1, y: -20 }, image)).toEqual({ x: 49, y: 25 });
    // Shrunk to fit: two image pixels for one screen pixel.
    expect(pixelAtPoint({ scale: 0.5, x: 0, y: 0 }, { x: 10, y: 0 }, image)).toEqual({ x: 70, y: 25 });
    // A view that cannot be inverted gives none.
    expect(pixelAtPoint({ scale: 0, x: 0, y: 0 }, { x: 0, y: 0 }, image)).toBeNull();
    expect(pixelAtPoint({ scale: 1, x: 0, y: 0 }, { x: 0, y: 0 }, { width: 0, height: 0 })).toBeNull();
  });
});

describe('the readout', () => {
  it('asks nothing and says how to read a value until the pointer is over the image', async () => {
    const h = api(() => Promise.resolve(pixel(0, 0, 0)));
    show(h.api, calibration());
    await afterSettle();
    expect(screen.getByRole('heading', { level: 2, name: 'Value under the cursor' })).toBeInTheDocument();
    expect(screen.getByText('Move the pointer over the image to read the value of a pixel.')).toBeInTheDocument();
    expect(h.getProductPixel).not.toHaveBeenCalled();
  });

  it('shows the position, the count and the brightness temperature in kelvin and in Celsius', async () => {
    const h = api((x, y) => Promise.resolve(pixel(x, y, 255)));
    const { pointer } = show(h.api, calibration());
    act(() => {
      pointer.set({ x: 2711, y: 1203 });
    });
    await afterSettle();
    expect(h.getProductPixel).toHaveBeenCalledTimes(1);
    const [calledId, calledX, calledY, options] = h.getProductPixel.mock.calls[0] ?? [];
    expect([calledId, calledX, calledY]).toEqual([ID, 2711, 1203]);
    expect(options?.signal).toBeInstanceOf(AbortSignal);
    expect(row('Position')).toHaveTextContent('column 2,711, line 1,203');
    expect(row('Count')).toHaveTextContent('255');
    // Count 255 of channel 13 is 89.62 K, which is -183.53 °C.
    expect(row('Brightness temperature')).toHaveTextContent('89.62 K');
    expect(row('Temperature in Celsius')).toHaveTextContent(/^-183\.53 °C$/);
    // The other end of the scale: count 0 is the warmest, 340.35 K.
    act(() => {
      pointer.set({ x: 1, y: 1 });
    });
    h.getProductPixel.mockImplementation((_id, x, y) => Promise.resolve(pixel(x, y, 0)));
    await afterSettle();
    expect(row('Count')).toHaveTextContent('0');
    expect(row('Brightness temperature')).toHaveTextContent('340.35 K');
    expect(row('Temperature in Celsius')).toHaveTextContent('67.20 °C');
  });

  it('reads only the last position when the pointer keeps moving, and nothing while it is still moving', async () => {
    const h = api((x, y) => Promise.resolve(pixel(x, y, 100)));
    const { pointer } = show(h.api, calibration());
    for (const x of [1, 2, 3, 4]) {
      act(() => {
        pointer.set({ x, y: 9 });
      });
    }
    expect(h.getProductPixel).not.toHaveBeenCalled();
    await afterSettle();
    expect(h.getProductPixel).toHaveBeenCalledTimes(1);
    expect(h.getProductPixel).toHaveBeenCalledWith(ID, 4, 9, expect.anything());
  });

  it('does not take a late answer for the pixel the pointer is now on', async () => {
    const answers: Array<(value: ProductPixel) => void> = [];
    const h = api(() => new Promise<ProductPixel>((resolve) => answers.push(resolve)));
    const { pointer } = show(h.api, calibration());
    act(() => {
      pointer.set({ x: 1, y: 1 });
    });
    await afterSettle();
    act(() => {
      pointer.set({ x: 2, y: 2 });
    });
    await afterSettle();
    expect(answers).toHaveLength(2);
    // The answer of the first request arrives after the second was made: it is not shown.
    await act(async () => {
      answers[0]?.(pixel(1, 1, 10));
      await Promise.resolve();
    });
    expect(screen.queryByText('column 1, line 1')).toBeNull();
    await act(async () => {
      answers[1]?.(pixel(2, 2, 20));
      await Promise.resolve();
    });
    expect(row('Position')).toHaveTextContent('column 2, line 2');
    expect(row('Count')).toHaveTextContent('20');
  });

  it('says a line was not received instead of showing its count as a measurement', async () => {
    const h = api((x, y) => Promise.resolve(pixel(x, y, 0, false)));
    const { pointer } = show(h.api, calibration());
    act(() => {
      pointer.set({ x: 5, y: 5 });
    });
    await afterSettle();
    expect(row('Count')).toHaveTextContent('0');
    expect(row('Brightness temperature')).toHaveTextContent('Not received');
    expect(screen.queryByText('Temperature in Celsius')).toBeNull();
    expect(screen.queryByText(/340/)).toBeNull();
  });

  it('shows a dash for a count the product gives no value to', async () => {
    const h = api((x, y) => Promise.resolve(pixel(x, y, 1)));
    const { pointer } = show(h.api, calibration({ values: [3, null, 1] }));
    act(() => {
      pointer.set({ x: 5, y: 5 });
    });
    await afterSettle();
    expect(within(row('Brightness temperature')).getByRole('img', { name: 'No value is defined for this count.' })).toHaveTextContent('—');
    expect(screen.queryByText('Temperature in Celsius')).toBeNull();
  });

  it('gives a reflectance factor with four decimals, no unit and no Celsius', async () => {
    const values = Array.from({ length: 256 }, (_, count) => (count * 1.2952) / 255);
    const h = api((x, y) => Promise.resolve(pixel(x, y, 255)));
    const { pointer } = show(
      h.api,
      calibration({
        quantity: 'reflectance_factor',
        name: 'toa_lambertian_equivalent_albedo_multiplied_by_cosine_solar_zenith_angle',
        unit: '1',
        direction: 'increasing',
        minValue: 0,
        maxValue: 1.2952,
        values,
      }),
    );
    act(() => {
      pointer.set({ x: 0, y: 0 });
    });
    await afterSettle();
    expect(row('Reflectance factor')).toHaveTextContent(/^1\.2952$/);
    expect(screen.queryByText('Temperature in Celsius')).toBeNull();
  });

  it('gives the unit and the name of a product it does not know, as text', async () => {
    const hostile = '<img src=x onerror=alert(1)>';
    const values = Array.from({ length: 256 }, (_, count) => count * 0.39);
    const h = api((x, y) => Promise.resolve(pixel(x, y, 100)));
    const { pointer, container } = show(
      h.api,
      calibration({ quantity: 'other', name: hostile, unit: 'mm', direction: 'increasing', minValue: 0, maxValue: 99.45, values }),
    );
    act(() => {
      pointer.set({ x: 0, y: 0 });
    });
    await afterSettle();
    expect(row(hostile)).toHaveTextContent('39.00 mm');
    expect(container.querySelector('img')).toBeNull();
    expect(screen.queryByText('Temperature in Celsius')).toBeNull();
  });

  it('says so when the pixels of the image cannot be read, and when a read fails', async () => {
    const unreadable = api(() => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.pixel_unavailable', message: 'm', status: 422 })));
    const first = show(unreadable.api, calibration());
    act(() => {
      first.pointer.set({ x: 1, y: 1 });
    });
    await afterSettle();
    expect(screen.getByText('The values of the pixels of this image cannot be read.')).toBeInTheDocument();
    first.unmount();
    const failing = api(() => Promise.reject(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'down', status: null })));
    const second = show(failing.api, calibration());
    act(() => {
      second.pointer.set({ x: 1, y: 1 });
    });
    await afterSettle();
    expect(screen.getByText('The value could not be read. Move the pointer to try again.')).toHaveAttribute('role', 'status');
  });

  it('is in Brazilian Portuguese with its decimal comma', async () => {
    const h = api((x, y) => Promise.resolve(pixel(x, y, 255)));
    const { pointer } = show(h.api, calibration(), 'pt-BR');
    expect(screen.getByRole('heading', { level: 2, name: 'Valor sob o cursor' })).toBeInTheDocument();
    act(() => {
      pointer.set({ x: 2711, y: 1203 });
    });
    await afterSettle();
    expect(row('Posição')).toHaveTextContent('coluna 2.711, linha 1.203');
    expect(row('Contagem')).toHaveTextContent('255');
    expect(row('Temperatura de brilho')).toHaveTextContent('89,62 K');
    expect(row('Temperatura em Celsius')).toHaveTextContent('-183,53 °C');
  });

  it('has no accessibility violation, with and without a value', async () => {
    const h = api((x, y) => Promise.resolve(pixel(x, y, 255)));
    const { pointer, container } = show(h.api, calibration());
    expect(await accessibilityViolations(container)).toEqual([]);
    act(() => {
      pointer.set({ x: 3, y: 4 });
    });
    await afterSettle();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('the readout of a colour version', () => {
  it('shows the colour as a swatch with its #rrggbb text and the samples, and no count and no value', async () => {
    const h = api((x, y) => Promise.resolve(colourPixel(x, y, [255, 128, 0])));
    const { pointer } = show(h.api, null);
    act(() => {
      pointer.set({ x: 12, y: 34 });
    });
    await afterSettle();
    expect(row('Position')).toHaveTextContent('column 12, line 34');
    expect(row('Colour')).toHaveTextContent('#ff8000');
    expect(within(row('Colour')).getByRole('img', { name: 'Colour of the pixel' })).toBeInTheDocument();
    expect(row('Red, green, blue')).toHaveTextContent('255, 128, 0');
    expect(screen.queryByText('Count', { selector: 'dt' })).toBeNull();
    expect(screen.queryByText('Brightness temperature')).toBeNull();
    expect(screen.queryByText('Opacity')).toBeNull();
    expect(screen.queryByText(/°C/)).toBeNull();
    expect(screen.getByText(/A colour is not a measurement: it has no count and no physical value/)).toBeInTheDocument();
    expect(screen.queryByText(/image data function/)).toBeNull();
  });

  it('adds the opacity for an image with transparency, and writes the swatch with it', async () => {
    const h = api((x, y) => Promise.resolve(colourPixel(x, y, [0, 10, 255, 128])));
    const { pointer, container } = show(h.api, null);
    act(() => {
      pointer.set({ x: 1, y: 2 });
    });
    await afterSettle();
    expect(row('Colour')).toHaveTextContent('#000aff');
    expect(row('Red, green, blue')).toHaveTextContent('0, 10, 255');
    expect(row('Opacity')).toHaveTextContent('128 of 255 (50%)');
    const colour = container.querySelector('.pixel-swatch-colour');
    expect(colour).toHaveStyle({ backgroundColor: 'rgb(0 10 255 / 0.5019607843137255)' });
  });

  it('says a pixel of a line that was not received is not received, with no colour', async () => {
    const h = api((x, y) => Promise.resolve(colourPixel(x, y, [0, 0, 0], false)));
    const { pointer } = show(h.api, null);
    act(() => {
      pointer.set({ x: 1, y: 2 });
    });
    await afterSettle();
    expect(row('Colour')).toHaveTextContent('Not received');
    expect(screen.queryByText('Red, green, blue')).toBeNull();
  });

  it('is in Brazilian Portuguese', async () => {
    const h = api((x, y) => Promise.resolve(colourPixel(x, y, [1, 2, 3, 255])));
    const { pointer } = show(h.api, null, 'pt-BR');
    act(() => {
      pointer.set({ x: 1, y: 2 });
    });
    await afterSettle();
    expect(row('Cor')).toHaveTextContent('#010203');
    expect(row('Vermelho, verde, azul')).toHaveTextContent('1, 2, 3');
    expect(row('Opacidade')).toHaveTextContent('255 de 255 (100%)');
    expect(screen.getByText(/Uma cor não é uma medição/)).toBeInTheDocument();
  });

  it('has no accessibility violation', async () => {
    const h = api((x, y) => Promise.resolve(colourPixel(x, y, [10, 20, 30, 40])));
    const { pointer, container } = show(h.api, null);
    act(() => {
      pointer.set({ x: 3, y: 4 });
    });
    await afterSettle();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('the guards of the colour pixel', () => {
  const grayAnswer = { id: ID, x: 1, y: 2, count: 200, received: true };
  const rgb = { id: ID, x: 1, y: 2, received: true, channels: 3, color: [1, 2, 3] };

  it('keep the grayscale answer exactly as it was: a count and nothing else', () => {
    expect(isProductPixel(grayAnswer)).toBe(true);
    expect(isProductPixel({ ...grayAnswer, count: undefined })).toBe(false);
    expect(isProductPixel({ id: ID, x: 1, y: 2, received: true })).toBe(false);
    expect(isProductPixel({ ...grayAnswer, count: 256 })).toBe(false);
  });

  it('accept RGB and RGBA and no count', () => {
    expect(isProductPixel(rgb)).toBe(true);
    expect(isProductPixel({ ...rgb, channels: 4, color: [1, 2, 3, 255] })).toBe(true);
  });

  it('refuse a colour answer that does not agree with itself or that has a count', () => {
    expect(isProductPixel({ ...rgb, channels: 4 })).toBe(false);
    expect(isProductPixel({ ...rgb, channels: 1, color: [1] })).toBe(false);
    expect(isProductPixel({ ...rgb, color: [1, 2, 256] })).toBe(false);
    expect(isProductPixel({ ...rgb, color: [1, 2, -1] })).toBe(false);
    expect(isProductPixel({ ...rgb, color: [1, 2, 1.5] })).toBe(false);
    expect(isProductPixel({ ...rgb, color: [1, 2, '3'] })).toBe(false);
    expect(isProductPixel({ ...rgb, color: 'ff8000' })).toBe(false);
    expect(isProductPixel({ ...rgb, count: 3 })).toBe(false);
    expect(isProductPixel({ id: ID, x: 1, y: 2, received: true, color: [1, 2, 3] })).toBe(false);
  });
});

describe('the guards of the calibration and of the pixel', () => {
  it('accept the shape the server sends and refuse what is not a table', () => {
    expect(isProductCalibration(calibration())).toBe(true);
    expect(isProductCalibration(calibration({ values: calibration().values.map((_, n) => (n === 3 ? null : n)) }))).toBe(true);
    expect(isProductCalibration(calibration({ values: [1, 2, 3] }))).toBe(false);
    expect(isProductCalibration(calibration({ bitsPerPixel: 11, values: new Array<number>(2048).fill(1) }))).toBe(false);
    expect(isProductCalibration(calibration({ direction: 'sideways' as 'increasing' }))).toBe(false);
    expect(isProductCalibration(calibration({ quantity: 'speed' as 'other' }))).toBe(false);
    expect(isProductCalibration(calibration({ values: calibration().values.map((_, n) => (n === 3 ? Number.NaN : n)) }))).toBe(false);
    expect(isProductCalibration({ ...calibration(), unit: 3 })).toBe(false);
    expect(isProductCalibration(null)).toBe(false);
    expect(isProductPixel(pixel(1, 2, 255))).toBe(true);
    expect(isProductPixel(pixel(1, 2, 256))).toBe(false);
    expect(isProductPixel({ ...pixel(1, 2, 3), received: 'yes' })).toBe(false);
    expect(isProductPixel({ ...pixel(1, 2, 3), x: -1 })).toBe(false);
  });

  it('keep a metadata answer valid with a calibration, with null and without the field', () => {
    const base = {
      id: ID,
      product: {
        satellite: null, channel: null, region: null, productType: 'image-abi', format: 'png', status: 'complete',
        time: '2026-11-14T12:05:00.000Z', timeFromReception: false, widthPx: 1, heightPx: 1, bitDepth: 8,
      },
      file: { format: 'png', sizeBytes: 1, checksum: 'c', checksumAlgorithm: 'sha256', path: null, storedAt: '2026-11-14T12:05:00.000Z' },
      reception: { reception: null, status: 'complete', plugin: 'goes-hrit' },
      sourceHeaders: [],
      derivedVersions: [],
    };
    expect(isProductMetadata(base)).toBe(true);
    expect(isProductMetadata({ ...base, calibration: null })).toBe(true);
    expect(isProductMetadata({ ...base, calibration: calibration() })).toBe(true);
    expect(isProductMetadata({ ...base, calibration: { ...calibration(), values: [] } })).toBe(false);
  });
});

// ---- the screen ----------------------------------------------------------------------------------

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

interface Screen {
  readonly getProductMetadata: ReturnType<typeof vi.fn<NonNullable<ViewerServices['api']['getProductMetadata']>>>;
  readonly getProductPixel: ReturnType<typeof vi.fn<NonNullable<ViewerServices['api']['getProductPixel']>>>;
}

async function openScreen(
  found: ProductDetail,
  withValues: ProductCalibration | null | 'absent',
  pixels = true,
  navigationOf?: ProductNavigation,
): Promise<Screen> {
  const getProductMetadata = vi.fn<NonNullable<ViewerServices['api']['getProductMetadata']>>(() =>
    Promise.resolve({
      id: found.id,
      product: {
        satellite: found.satellite, channel: found.channel, region: found.region, productType: found.productType,
        format: found.format, status: found.status, time: found.time, timeFromReception: false,
        widthPx: found.widthPx, heightPx: found.heightPx, bitDepth: found.bitDepth,
      },
      file: { format: 'png', sizeBytes: 1, checksum: 'c', checksumAlgorithm: 'sha256', path: null, storedAt: found.time },
      reception: { reception: null, status: found.status, plugin: 'goes-hrit' },
      sourceHeaders: [],
      derivedVersions: [],
      ...(withValues === 'absent' ? {} : { calibration: withValues }),
      ...(navigationOf === undefined ? {} : { navigation: navigationOf }),
    }),
  );
  const getProductPixel = vi.fn<NonNullable<ViewerServices['api']['getProductPixel']>>((_id, x, y) =>
    Promise.resolve({ ...pixel(x, y, 255), ...(navigationOf === undefined ? {} : { location: LIMA }) }),
  );
  const services: ViewerServices = {
    api: {
      getProduct: () => Promise.resolve(found),
      getProductNeighbors: () => Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
      getTilesManifest: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      getProductMetadata,
      ...(pixels ? { getProductPixel } : {}),
    },
    fetcher: () => Promise.resolve(new Response(new Uint8Array([0x89, 0x50, 0x4e, 0x47]), { headers: { 'Content-Type': 'image/png' } })),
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
  return { getProductMetadata, getProductPixel };
}

describe('the Image Viewer with physical values', () => {
  beforeEach(() => {
    let next = 0;
    Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
    Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
  });

  afterEach(() => {
    Reflect.deleteProperty(URL, 'createObjectURL');
    Reflect.deleteProperty(URL, 'revokeObjectURL');
  });

  it('offers the value under the cursor where the product has a calibration, and asks nothing before the pointer moves', async () => {
    const screenState = await openScreen(product(), calibration());
    expect(screenState.getProductMetadata).toHaveBeenCalledWith(ID, expect.anything());
    expect(screen.getByRole('heading', { level: 2, name: 'Value under the cursor' })).toBeInTheDocument();
    expect(screenState.getProductPixel).not.toHaveBeenCalled();
  });

  it.each([
    ['a null calibration', null, true],
    ['no calibration field', 'absent', true],
    ['no pixel service', calibration(), false],
  ] as const)('offers nothing with %s', async (_name, values, pixels) => {
    await openScreen(product(), values, pixels);
    expect(screen.queryByRole('heading', { name: 'Value under the cursor' })).toBeNull();
  });

  it('does not even ask for the metadata of a product that is not an image', async () => {
    const text = await openScreen(product({ media: 'other', format: 'txt' }), calibration());
    expect(screen.queryByRole('heading', { name: 'Value under the cursor' })).toBeNull();
    expect(text.getProductMetadata).not.toHaveBeenCalled();
  });
});

// ---- latitude and longitude (task 245) -----------------------------------------------------------

/** The navigation of the real GOES-19 full disk of 2026-11-14 (fixed grid of its ancillary text). */
const FULL_DISK: ProductNavigation = {
  projection: 'geos(-75.0)',
  subSatelliteLongitude: -75,
  sweepAxis: 'x',
  source: 'fixed_grid',
  columnOriginRad: -0.151843995,
  columnStepRad: 0.000056,
  lineOriginRad: 0.151843995,
  lineStepRad: -0.000056,
  semiMajorAxisM: 6378137,
  semiMinorAxisM: 6356752.31414,
  perspectivePointHeightM: 35786023,
};

/** A ground point south and west of the equator and Greenwich (Lima, as the server would send it). */
const LIMA: PixelLocation = { onDisk: true, latitude: -12.0464, longitude: -77.0428, sunElevation: 61.2 };

const located = (x: number, y: number, location: PixelLocation): ProductPixel => ({ ...pixel(x, y, 120), location });

describe('the readout of a georeferenced image', () => {
  it('adds the latitude and longitude of the pixel with their hemispheres, and says where they come from', async () => {
    const h = api((x, y) => Promise.resolve(located(x, y, LIMA)));
    const { pointer } = show(h.api, calibration());
    act(() => {
      pointer.set({ x: 2600, y: 2950 });
    });
    await afterSettle();
    expect(row('Latitude')).toHaveTextContent(/^12\.046° S$/);
    expect(row('Longitude')).toHaveTextContent(/^77\.043° W$/);
    expect(row('Count')).toHaveTextContent('120');
    expect(screen.getByText(/native geostationary projection of the image/)).toBeInTheDocument();
    // North and east of the origins.
    h.getProductPixel.mockImplementation((_id, x, y) => Promise.resolve(located(x, y, { onDisk: true, latitude: 14.72, longitude: 17.5 })));
    act(() => {
      pointer.set({ x: 5088, y: 1971 });
    });
    await afterSettle();
    expect(row('Latitude')).toHaveTextContent('14.720° N');
    expect(row('Longitude')).toHaveTextContent('17.500° E');
  });

  it('says a pixel off the disk shows space, with no latitude or longitude', async () => {
    const h = api((x, y) => Promise.resolve(located(x, y, { onDisk: false })));
    const { pointer } = show(h.api, calibration());
    act(() => {
      pointer.set({ x: 0, y: 0 });
    });
    await afterSettle();
    expect(row('Latitude')).toHaveTextContent('Off the disk: this pixel shows space, not the Earth.');
    expect(screen.queryByText('Longitude', { selector: 'dt' })).toBeNull();
  });

  it('shows no location for an image the server does not georeference', async () => {
    const h = api((x, y) => Promise.resolve(pixel(x, y, 255)));
    const { pointer } = show(h.api, calibration());
    act(() => {
      pointer.set({ x: 3, y: 4 });
    });
    await afterSettle();
    expect(screen.queryByText('Latitude', { selector: 'dt' })).toBeNull();
    expect(screen.queryByText(/native geostationary projection/)).toBeNull();
  });

  it('is in Brazilian Portuguese with L and O for east and west', async () => {
    const h = api((x, y) => Promise.resolve(located(x, y, LIMA)));
    const { pointer } = show(h.api, calibration(), 'pt-BR');
    act(() => {
      pointer.set({ x: 2600, y: 2950 });
    });
    await afterSettle();
    expect(row('Latitude')).toHaveTextContent('12,046° S');
    expect(row('Longitude')).toHaveTextContent('77,043° O');
    h.getProductPixel.mockImplementation((_id, x, y) => Promise.resolve(located(x, y, { onDisk: false })));
    act(() => {
      pointer.set({ x: 0, y: 0 });
    });
    await afterSettle();
    expect(row('Latitude')).toHaveTextContent('Fora do disco');
  });

  it('has no accessibility violation', async () => {
    const h = api((x, y) => Promise.resolve(located(x, y, LIMA)));
    const { pointer, container } = show(h.api, calibration());
    act(() => {
      pointer.set({ x: 3, y: 4 });
    });
    await afterSettle();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('the guards of the navigation and of the location', () => {
  it('accept the shapes the server sends', () => {
    expect(isProductNavigation(FULL_DISK)).toBe(true);
    expect(isProductNavigation({ ...FULL_DISK, source: 'navigation_record', sweepAxis: 'y' })).toBe(true);
    expect(isPixelLocation(LIMA)).toBe(true);
    expect(isPixelLocation({ onDisk: true, latitude: 1, longitude: 2 })).toBe(true);
    expect(isPixelLocation({ onDisk: false })).toBe(true);
    expect(isProductPixel(located(1, 2, LIMA))).toBe(true);
  });

  it('refuse what is not a navigation or a location', () => {
    expect(isProductNavigation({ ...FULL_DISK, sweepAxis: 'z' })).toBe(false);
    expect(isProductNavigation({ ...FULL_DISK, source: 'guess' })).toBe(false);
    expect(isProductNavigation({ ...FULL_DISK, columnStepRad: 'x' })).toBe(false);
    expect(isPixelLocation({ onDisk: true, latitude: 91, longitude: 0 })).toBe(false);
    expect(isPixelLocation({ onDisk: true, latitude: 0, longitude: 181 })).toBe(false);
    expect(isPixelLocation({ onDisk: true, latitude: 0 })).toBe(false);
    expect(isPixelLocation({ onDisk: false, latitude: 0, longitude: 0 })).toBe(false);
    expect(isPixelLocation({ onDisk: true, latitude: 0, longitude: 0, sunElevation: 120 })).toBe(false);
    expect(isProductPixel({ ...pixel(1, 2, 3), location: { onDisk: 'yes' } })).toBe(false);
  });

  it('keep a metadata answer valid with a navigation, with null and without the field', () => {
    const base = {
      id: ID,
      product: {
        satellite: null, channel: null, region: null, productType: 'image-abi', format: 'png', status: 'complete',
        time: '2026-11-14T12:05:00.000Z', timeFromReception: false, widthPx: 1, heightPx: 1, bitDepth: 8,
      },
      file: { format: 'png', sizeBytes: 1, checksum: 'c', checksumAlgorithm: 'sha256', path: null, storedAt: '2026-11-14T12:05:00.000Z' },
      reception: { reception: null, status: 'complete', plugin: 'goes-hrit' },
      sourceHeaders: [],
      derivedVersions: [],
    };
    expect(isProductMetadata({ ...base, navigation: null })).toBe(true);
    expect(isProductMetadata({ ...base, navigation: FULL_DISK })).toBe(true);
    expect(isProductMetadata({ ...base, navigation: { ...FULL_DISK, projection: 7 } })).toBe(false);
  });
});

describe('the Image Viewer with a navigation', () => {
  beforeEach(() => {
    let next = 0;
    Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
    Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
  });

  afterEach(() => {
    Reflect.deleteProperty(URL, 'createObjectURL');
    Reflect.deleteProperty(URL, 'revokeObjectURL');
  });

  it('offers the readout for an image with a navigation and no calibration, without the text of a colour version', async () => {
    await openScreen(product(), null, true, FULL_DISK);
    expect(screen.getByRole('heading', { level: 2, name: 'Value under the cursor' })).toBeInTheDocument();
    expect(screen.queryByText(/A colour is not a measurement/)).toBeNull();
  });
});
