// SPDX-License-Identifier: GPL-3.0-or-later

import react from '@vitejs/plugin-react';
import { loadEnv } from 'vite';
import { defineConfig } from 'vitest/config';

import pkg from './package.json' with { type: 'json' };

export default defineConfig(({ mode }) => ({
  plugins: [react()],
  // Application version, from the single version source of the frontend (mirrors the workspace version).
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  // Served from the root of the application binary (embedded by task 024).
  base: '/',
  server: {
    // The development server is reachable from this computer only.
    host: '127.0.0.1',
    strictPort: true,
    // The tests compare the texts of the colour tables with the Rust sources that define them (task 449).
    fs: { allow: ['.', '../crates'] },
    // The interface is a client of the backend (task 024): API calls go to the local backend, so
    // the page and the API share one origin, as in production. The backend port is the default one;
    // set SWR_BACKEND_URL to use another (`SATWEBRECEIVER_NETWORK_PORT`).
    proxy: {
      // `ws: true` forwards the WebSocket endpoint (`/api/v1/ws`) as well.
      '/api': {
        target: loadEnv(mode, '.', 'SWR_')['SWR_BACKEND_URL'] ?? 'http://127.0.0.1:8790',
        ws: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    // Files are named with a content hash (Vite default); no source maps are published.
    sourcemap: false,
    // No asset is inlined as a data: URI. The content security policy of the backend allows fonts
    // only from the same origin (docs/security/network-security.md#security-headers).
    assetsInlineLimit: 0,
  },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
    // A hang bound above the 30 s of the testing-library waits (src/test/setup.ts), never what makes a test pass.
    testTimeout: 60_000,
    // Tests read the stylesheets as text (`?raw`) to check tokens; by default Vitest empties CSS files.
    css: { include: [/\.css\?raw$/] },
  },
}));
