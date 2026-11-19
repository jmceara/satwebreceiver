// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  INTERFACE_MODE_KEY,
  LEGACY_MODE_KEY,
  parseInterfaceMode,
  readInterfaceMode,
  shownIn,
  storeInterfaceMode,
} from './interfaceMode';

beforeEach(() => {
  window.localStorage.clear();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('the stored interface mode', () => {
  it('reads anything other than advanced as simple', () => {
    expect(parseInterfaceMode('advanced')).toBe('advanced');
    expect(parseInterfaceMode('simple')).toBe('simple');
    expect(parseInterfaceMode('Advanced')).toBe('simple');
    expect(parseInterfaceMode('')).toBe('simple');
    expect(parseInterfaceMode(null)).toBe('simple');
    expect(parseInterfaceMode(undefined)).toBe('simple');
  });

  it('is simple in a fresh browser and keeps the choice', () => {
    expect(readInterfaceMode()).toBe('simple');
    storeInterfaceMode('advanced');
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('advanced');
    expect(readInterfaceMode()).toBe('advanced');
    storeInterfaceMode('simple');
    expect(readInterfaceMode()).toBe('simple');
  });

  it('moves the choice of the reception mode of task 234 to the new key', () => {
    window.localStorage.setItem(LEGACY_MODE_KEY, 'advanced');
    expect(readInterfaceMode()).toBe('advanced');
    expect(window.localStorage.getItem(INTERFACE_MODE_KEY)).toBe('advanced');
    expect(window.localStorage.getItem(LEGACY_MODE_KEY)).toBeNull();
  });

  it('prefers the new key when both exist', () => {
    window.localStorage.setItem(LEGACY_MODE_KEY, 'advanced');
    window.localStorage.setItem(INTERFACE_MODE_KEY, 'simple');
    expect(readInterfaceMode()).toBe('simple');
  });

  it('keeps the old choice when the migration cannot write', () => {
    window.localStorage.setItem(LEGACY_MODE_KEY, 'advanced');
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(readInterfaceMode()).toBe('advanced');
    expect(window.localStorage.getItem(LEGACY_MODE_KEY)).toBe('advanced');
  });

  it('is simple when the storage cannot be read, and storing fails silently', () => {
    window.localStorage.setItem(INTERFACE_MODE_KEY, 'advanced');
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(readInterfaceMode()).toBe('simple');
    expect(() => {
      storeInterfaceMode('advanced');
    }).not.toThrow();
  });

  it('shows simple things in both modes and advanced ones only in the Advanced mode', () => {
    expect(shownIn('simple', 'simple')).toBe(true);
    expect(shownIn('advanced', 'simple')).toBe(true);
    expect(shownIn('advanced', 'advanced')).toBe(true);
    expect(shownIn('simple', 'advanced')).toBe(false);
  });
});
