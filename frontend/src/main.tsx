// SPDX-License-Identifier: GPL-3.0-or-later

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { api } from './api';
import { PUBLIC_PAGE_PATH } from './api/publicGallery';
import { installErrorReporting } from './api/reportError';
import { App } from './app/App';
import { Providers } from './app/Providers';
import { applyLanguage, readLanguage } from './i18n/language';
import './styles/index.css';

const container = document.getElementById('root');
if (container === null) {
  throw new Error('The root element is missing from index.html');
}

// The document language is set before the first render; the provider keeps it in step afterwards.
applyLanguage(readLanguage());

const path = window.location.pathname;
if (path === PUBLIC_PAGE_PATH || path.startsWith(`${PUBLIC_PAGE_PATH}/`)) {
  // The public gallery (task 274): its own small root, loaded apart, without the session or the WebSocket.
  const root = createRoot(container);
  void import('./public/PublicRoot').then(({ PublicRoot }) => {
    root.render(
      <StrictMode>
        <PublicRoot />
      </StrictMode>,
    );
  });
} else {
  // What the interface cannot handle is reported to the server, which logs it (task 156).
  installErrorReporting((report) => api.reportFrontendError(report));

  createRoot(container).render(
    <StrictMode>
      <Providers>
        <App />
      </Providers>
    </StrictMode>,
  );
}
