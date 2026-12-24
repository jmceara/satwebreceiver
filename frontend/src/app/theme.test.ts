// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import themeInit from '../../public/theme-init.js?raw';
import { applyTheme, currentTheme, parseTheme, readTheme, setTheme, THEME_STORAGE_KEY } from './theme';

beforeEach(() => {
  window.localStorage.clear();
  delete document.documentElement.dataset.theme;
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('theme', () => {
  it('is light by default', () => {
    expect(readTheme()).toBe('light');
    expect(currentTheme()).toBe('light');
  });

  it('applies the choice to the document and keeps it in the browser', () => {
    setTheme('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('dark');
    expect(readTheme()).toBe('dark');
    expect(currentTheme()).toBe('dark');
    setTheme('light');
    expect(readTheme()).toBe('light');
    expect(document.documentElement.dataset.theme).toBe('light');
  });

  it('applies a theme without storing it', () => {
    applyTheme('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBeNull();
  });

  it.each(['blue', '', 'DARK', 'null'])('falls back to light for the invalid stored value %j', (value) => {
    window.localStorage.setItem(THEME_STORAGE_KEY, value);
    expect(readTheme()).toBe('light');
  });

  it('parses any non-string value as light', () => {
    expect(parseTheme(undefined)).toBe('light');
    expect(parseTheme(42)).toBe('light');
    expect(parseTheme('dark')).toBe('dark');
  });

  it('survives blocked storage', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(readTheme()).toBe('light');
    expect(() => {
      setTheme('dark');
    }).not.toThrow();
    expect(document.documentElement.dataset.theme).toBe('dark');
  });
});

describe('theme-init.js (runs before the first paint)', () => {
  function run() {
    // Runs the file as the browser would: as a classic script added to the document.
    const script = document.createElement('script');
    script.textContent = themeInit;
    document.head.append(script);
    script.remove();
  }

  it('applies the stored dark theme', () => {
    window.localStorage.setItem(THEME_STORAGE_KEY, 'dark');
    run();
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
  });

  it('applies light when nothing or something invalid is stored', () => {
    run();
    expect(document.documentElement.getAttribute('data-theme')).toBe('light');
    window.localStorage.setItem(THEME_STORAGE_KEY, 'purple');
    run();
    expect(document.documentElement.getAttribute('data-theme')).toBe('light');
  });

  it('follows the browser copy of the preferences before the older key', () => {
    window.localStorage.setItem(THEME_STORAGE_KEY, 'light');
    window.localStorage.setItem('swr.uiPreferences', JSON.stringify({ effective: { theme: 'dark' } }));
    run();
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
  });

  it('follows the colour scheme of the device for system', () => {
    window.localStorage.setItem('swr.uiPreferences', JSON.stringify({ effective: { theme: 'system' } }));
    for (const dark of [true, false]) {
      window.matchMedia = (() => ({ matches: dark })) as unknown as typeof window.matchMedia;
      run();
      expect(document.documentElement.getAttribute('data-theme')).toBe(dark ? 'dark' : 'light');
    }
  });

  it('falls back to the older key when the copy is damaged', () => {
    window.localStorage.setItem(THEME_STORAGE_KEY, 'dark');
    window.localStorage.setItem('swr.uiPreferences', '{broken');
    run();
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
  });

  it('applies light when storage is blocked', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    run();
    expect(document.documentElement.getAttribute('data-theme')).toBe('light');
  });

  it('is loaded by index.html as an external, non-module script', async () => {
    const { default: html } = await import('../../index.html?raw');
    const page = new DOMParser().parseFromString(html, 'text/html');
    const script = page.querySelector('script[src="/theme-init.js"]');
    expect(script).not.toBeNull();
    expect(script?.getAttribute('type')).toBeNull();
    expect(script?.hasAttribute('defer')).toBe(false);
  });
});
