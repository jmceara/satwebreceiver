// SPDX-License-Identifier: GPL-3.0-or-later

import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

import pkg from './package.json' with { type: 'json' };

export default defineConfig({
  plugins: [react()],
  // Application version, from the single version source of the frontend (mirrors the workspace version).
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  // Served from the root of the application binary (embedded by task 024).
  base: '/',
  server: {
    // The development server is reachable from this computer only.
    host: '127.0.0.1',
    strictPort: true,
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    // Files are named with a content hash (Vite default); no source maps are published.
    sourcemap: false,
  },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
    // Tests read the stylesheets as text (`?raw`) to check tokens; by default Vitest empties CSS files.
    css: { include: [/\.css\?raw$/] },
  },
});
