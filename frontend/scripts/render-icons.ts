// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

import { chromium } from '@playwright/test';

/**
 * Renders the PNG icons of the installable web app from `public/icons/icon.svg` (task 225).
 * Run on demand with `npm run icons`; the PNGs are committed, so a build never needs a browser.
 * Playwright is already installed for the end-to-end tests; `SWR_E2E_CHANNEL` selects an installed
 * browser (for example `msedge`) instead of the downloaded Chromium, as in `playwright.config.ts`.
 *
 * Every size shows the same square, full-bleed artwork: the glyph stays inside the central 80 %, so the
 * same picture also serves as the maskable icon.
 */
const OUTPUTS = [
  { file: 'icon-192.png', size: 192 },
  { file: 'icon-512.png', size: 512 },
  { file: 'icon-maskable-512.png', size: 512 },
  { file: 'apple-touch-icon-180.png', size: 180 },
] as const;

const directory = resolve(import.meta.dirname, '..', 'public', 'icons');
const svg = readFileSync(join(directory, 'icon.svg'), 'utf-8');
const channel = process.env['SWR_E2E_CHANNEL'];

const browser = await chromium.launch(channel === undefined || channel === '' ? {} : { channel });
try {
  for (const { file, size } of OUTPUTS) {
    const page = await browser.newPage({ viewport: { width: size, height: size }, deviceScaleFactor: 1 });
    const markup = svg.replace('width="512" height="512"', `width="${String(size)}" height="${String(size)}"`);
    await page.setContent(`<!doctype html><html><body style="margin:0;background:#0B0E14">${markup}</body></html>`);
    writeFileSync(join(directory, file), await page.screenshot({ type: 'png', clip: { x: 0, y: 0, width: size, height: size } }));
    await page.close();
    console.log(`${file} (${String(size)} x ${String(size)})`);
  }
} finally {
  await browser.close();
}
