// SPDX-License-Identifier: GPL-3.0-or-later

import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { useOpacity } from './useOpacity';

describe('the opacity of the fade', () => {
  it('starts from the address and shows a change at once, writing it to the address', () => {
    const write = vi.fn();
    const { result } = renderHook(({ address }) => useOpacity(address, write), { initialProps: { address: 50 } });
    expect(result.current[0]).toBe(50);
    act(() => {
      result.current[1](51);
    });
    expect(result.current[0]).toBe(51);
    expect(write).toHaveBeenCalledWith(51);
  });

  it('keeps the newest value while the address still holds an older one, as with keys that repeat', () => {
    const { result, rerender } = renderHook(({ address }) => useOpacity(address, vi.fn()), { initialProps: { address: 50 } });
    act(() => {
      result.current[1](51);
      result.current[1](52);
      result.current[1](53);
    });
    // The address arrives late and in steps: it must not take the slider back.
    rerender({ address: 51 });
    expect(result.current[0]).toBe(53);
    rerender({ address: 53 });
    expect(result.current[0]).toBe(53);
  });

  it('follows the address when it changes by itself, such as back and forward or a copied address', () => {
    const { result, rerender } = renderHook(({ address }) => useOpacity(address, vi.fn()), { initialProps: { address: 50 } });
    act(() => {
      result.current[1](51);
    });
    rerender({ address: 51 });
    // Everything written has come back: a different value is somebody else's.
    rerender({ address: 20 });
    expect(result.current[0]).toBe(20);
    // And a value written before that was already seen is no longer taken to be ours.
    rerender({ address: 51 });
    expect(result.current[0]).toBe(51);
  });
});
