// SPDX-License-Identifier: GPL-3.0-or-later

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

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

createRoot(container).render(
  <StrictMode>
    <Providers>
      <App />
    </Providers>
  </StrictMode>,
);
