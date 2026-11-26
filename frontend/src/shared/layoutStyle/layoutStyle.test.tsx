// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { installMatchMedia, setNarrow } from '../../test/matchMedia';
import {
  LAYOUT_STYLE_KEY,
  parseLayoutStyleChoice,
  readLayoutStyleChoice,
  resolveLayoutStyle,
  storeLayoutStyleChoice,
  useLayoutStyle,
} from '.';

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('the stored layout style choice', () => {
  it('keeps the five values and reads anything else as auto', () => {
    for (const value of ['auto', 'list-detail', 'table-panel', 'item-page', 'levels']) {
      expect(parseLayoutStyleChoice(value)).toBe(value);
    }
    for (const value of ['Levels', '', 'grid', null, undefined, 3]) {
      expect(parseLayoutStyleChoice(value)).toBe('auto');
    }
  });

  it('is auto in a fresh browser, keeps the choice and ignores an unknown stored value', () => {
    expect(readLayoutStyleChoice()).toBe('auto');
    storeLayoutStyleChoice('item-page');
    expect(window.localStorage.getItem(LAYOUT_STYLE_KEY)).toBe('item-page');
    expect(readLayoutStyleChoice()).toBe('item-page');
    window.localStorage.setItem(LAYOUT_STYLE_KEY, 'nonsense');
    expect(readLayoutStyleChoice()).toBe('auto');
  });

  it('means auto when the storage cannot be read and survives a write that fails', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(readLayoutStyleChoice()).toBe('auto');
    expect(() => {
      storeLayoutStyleChoice('levels');
    }).not.toThrow();
  });
});

describe('the resolved style', () => {
  it('gives an explicit choice as it is and decides auto by the width', () => {
    expect(resolveLayoutStyle('table-panel', true)).toBe('table-panel');
    expect(resolveLayoutStyle('levels', false)).toBe('levels');
    expect(resolveLayoutStyle('auto', true)).toBe('levels');
    expect(resolveLayoutStyle('auto', false)).toBe('list-detail');
  });

  function Probe() {
    const { choice, style } = useLayoutStyle();
    return <p>{`${choice}/${style}`}</p>;
  }

  it('is levels at 880 px and list-detail at 881 px while the choice is auto', () => {
    installMatchMedia(true, 880);
    const { unmount } = render(<Probe />);
    expect(screen.getByText('auto/levels')).toBeInTheDocument();
    unmount();
    installMatchMedia(true, 881);
    render(<Probe />);
    expect(screen.getByText('auto/list-detail')).toBeInTheDocument();
  });

  it('follows the window on resize', () => {
    installMatchMedia(false);
    render(<Probe />);
    expect(screen.getByText('auto/list-detail')).toBeInTheDocument();
    setNarrow(true, 700);
    expect(screen.getByText('auto/levels')).toBeInTheDocument();
    setNarrow(true, 881);
    expect(screen.getByText('auto/list-detail')).toBeInTheDocument();
  });

  it('does not follow the window when a style is chosen', () => {
    window.localStorage.setItem(LAYOUT_STYLE_KEY, 'item-page');
    installMatchMedia(true, 400);
    render(<Probe />);
    expect(screen.getByText('item-page/item-page')).toBeInTheDocument();
  });
});
