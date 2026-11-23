// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import { createApiClient } from '../api/client';
import { I18nProvider } from '../i18n/I18nProvider';
import { PublicGalleryApp } from './PublicGalleryApp';

/**
 * The root of the public page (`/public`, task 274): the language and the gallery only. No session, no WebSocket, no
 * menu, no error reporting to the server (it needs a session): nothing of the private interface is loaded with it.
 */
export function PublicRoot() {
  const api = useMemo(() => createApiClient(), []);
  return (
    <I18nProvider>
      <PublicGalleryApp api={api} />
    </I18nProvider>
  );
}
