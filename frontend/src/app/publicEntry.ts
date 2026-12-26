// SPDX-License-Identifier: GPL-3.0-or-later

import { api } from '../api';
import { PUBLIC_PAGE_PATH } from '../api/publicGallery';

/** The address of the sign-in screen for who is at the public page and administers the station. */
export const SIGN_IN_ADDRESS = '/?signin';

/**
 * A visitor who is not signed in and opens the address of the station gets its public page, when the station has one
 * on. Answers whether the browser is on its way there. Any other address, and `/?signin`, keeps the sign-in screen.
 */
export async function enterPublicPage(signal?: AbortSignal): Promise<boolean> {
  if (window.location.pathname !== '/' || new URLSearchParams(window.location.search).has('signin')) return false;
  try {
    const page = await api.getPublicGallery({ timeoutMs: 5_000, ...(signal === undefined ? {} : { signal }) });
    // Only an answer that describes a gallery: anything else keeps the sign-in screen.
    if (!Array.isArray((page as { readonly products?: unknown }).products)) return false;
  } catch {
    return false;
  }
  window.location.replace(PUBLIC_PAGE_PATH);
  return true;
}
