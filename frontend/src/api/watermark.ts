// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from './client';

/** Shapes of the sample the editor offers: the aspect ratios a position given as fractions has to suit. */
export const WATERMARK_SHAPES = ['1:1', '16:9', '4:3'] as const;
export type WatermarkShape = (typeof WATERMARK_SHAPES)[number];

/** The limits of a logo (ADR-043), shown beside the upload; the station checks them again. */
export const MAX_LOGO_BYTES = 2 * 1024 * 1024;
export const MAX_LOGO_SIDE = 2048;
export const LOGO_TYPES = ['image/png', 'image/jpeg', 'image/webp'] as const;

/** The sample marked by the station: a PNG, and where the mark was drawn in its pixels. */
export interface WatermarkPreview {
  readonly width: number;
  readonly height: number;
  readonly mediaType: string;
  /** The PNG in base 64. */
  readonly image: string;
  readonly bounds: { readonly x: number; readonly y: number; readonly width: number; readonly height: number };
}

/** A logo the station stored: the value of `images.watermark.logo.file`. */
export interface WatermarkLogo {
  readonly file: string;
  readonly width: number;
  readonly height: number;
}

type Json = Record<string, unknown>;
const isObject = (value: unknown): value is Json => typeof value === 'object' && value !== null && !Array.isArray(value);
const isNumber = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value);

const isPreview = (value: unknown): value is WatermarkPreview =>
  isObject(value) &&
  isNumber(value['width']) &&
  isNumber(value['height']) &&
  typeof value['mediaType'] === 'string' &&
  typeof value['image'] === 'string' &&
  isObject(value['bounds']) &&
  isNumber(value['bounds']['x']) &&
  isNumber(value['bounds']['y']) &&
  isNumber(value['bounds']['width']) &&
  isNumber(value['bounds']['height']);

const isLogo = (value: unknown): value is WatermarkLogo =>
  isObject(value) && typeof value['file'] === 'string' && isNumber(value['width']) && isNumber(value['height']);

/** The watermark editor resources (`docs/modules/swr-api.md#watermark-editor`). */
export interface WatermarkApi {
  /** The sample of `shape`, marked by the station as `watermark` (the draft of `images.watermark`) says. */
  previewWatermark: (
    watermark: Record<string, unknown>,
    shape: WatermarkShape,
    width: number,
    options?: { readonly signal?: AbortSignal },
  ) => Promise<WatermarkPreview>;
  /** Stores a logo; the answer names it. The configuration is changed by the page's Save, not here. */
  uploadWatermarkLogo: (file: Blob) => Promise<WatermarkLogo>;
  /** The address of a stored logo. */
  logoUrl: (name: string) => string;
}

const BASE = '/api/v1/images/watermark';

/** The watermark editor resources over a client. */
export function watermarkApi(client: Pick<ApiClient, 'request'>): WatermarkApi {
  const { request } = client;
  return {
    previewWatermark: (watermark, shape, width, options) =>
      request(`${BASE}/preview`, isPreview, {
        method: 'POST',
        body: { watermark, shape, width },
        ...(options?.signal === undefined ? {} : { signal: options.signal }),
      }),
    uploadWatermarkLogo: (file) =>
      request(`${BASE}/logo`, isLogo, {
        method: 'POST',
        rawBody: file,
        contentType: (LOGO_TYPES as readonly string[]).includes(file.type) ? file.type : 'application/octet-stream',
      }),
    logoUrl: (name) => `${BASE}/logo/${encodeURIComponent(name)}`,
  };
}
