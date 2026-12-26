// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it, vi } from 'vitest';

import { api } from '../api';
import { enterPublicPage } from './publicEntry';

const replace = vi.fn();
const at = (pathname: string, search = '') => {
  vi.stubGlobal('location', { pathname, search, replace });
};

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  replace.mockClear();
});

describe('enterPublicPage', () => {
  it('sends a visitor at the address of the station to its public page', async () => {
    at('/');
    vi.spyOn(api, 'getPublicGallery').mockResolvedValue({ products: [] } as never);
    expect(await enterPublicPage()).toBe(true);
    expect(replace).toHaveBeenCalledWith('/public');
  });

  it('keeps the sign-in screen when the public page is off', async () => {
    at('/');
    vi.spyOn(api, 'getPublicGallery').mockRejectedValue(new Error('404'));
    expect(await enterPublicPage()).toBe(false);
    expect(replace).not.toHaveBeenCalled();
  });

  it.each([
    ['/', '?signin'],
    ['/image-gallery', ''],
  ])('keeps the sign-in screen at %s%s', async (path, search) => {
    at(path, search);
    const asked = vi.spyOn(api, 'getPublicGallery');
    expect(await enterPublicPage()).toBe(false);
    expect(asked).not.toHaveBeenCalled();
  });
});
