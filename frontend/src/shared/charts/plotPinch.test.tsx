// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render } from '@testing-library/react';
import { useRef } from 'react';
import { describe, expect, it, vi } from 'vitest';

import { pinchWindow, usePlotPinch } from './usePlotPinch';

function Plot({ setWindow }: { readonly setWindow: (from: number, to: number) => void }) {
  const host = useRef<HTMLDivElement>(null);
  usePlotPinch(host, [0, 1000], setWindow, true);
  return <div ref={host} data-testid="plot" />;
}

function plot() {
  const setWindow = vi.fn();
  const { getByTestId } = render(<Plot setWindow={setWindow} />);
  const element = getByTestId('plot');
  element.getBoundingClientRect = () => new DOMRect(100, 0, 200, 100);
  const touch = (type: 'pointerDown' | 'pointerMove' | 'pointerUp', pointerId: number, clientX: number, pointerType = 'touch') => {
    act(() => {
      fireEvent[type](element, { pointerId, clientX, pointerType });
    });
  };
  return { setWindow, touch };
}

describe('the pinch on the plot', () => {
  it('keeps the moment under each finger', () => {
    // From 40 % and 60 % to 20 % and 80 %: three times nearer, about the middle.
    const near = pinchWindow([0, 900], [0.4, 0.6], [0.2, 0.8]);
    expect(near?.[0]).toBeCloseTo(300);
    expect(near?.[1]).toBeCloseTo(600);
    // Two fingers moved together only move the window.
    const moved = pinchWindow([100, 200], [0.4, 0.6], [0.2, 0.4]);
    expect(moved?.[0]).toBeCloseTo(120);
    expect(moved?.[1]).toBeCloseTo(220);
    expect(pinchWindow([0, 900], [0.4, 0.6], [0.6, 0.4])).toBeNull();
    expect(pinchWindow([0, 900], [0.5, 0.5], [0.2, 0.8])).toBeNull();
  });

  it('zooms with two touches', () => {
    const { setWindow, touch } = plot();
    touch('pointerDown', 1, 180);
    touch('pointerDown', 2, 220);
    touch('pointerMove', 1, 140);
    touch('pointerMove', 2, 260);
    touch('pointerUp', 2, 260);
    const [from, to] = setWindow.mock.lastCall as [number, number];
    expect(from).toBeCloseTo(1000 / 3);
    expect(to).toBeCloseTo(2000 / 3);
    const calls = setWindow.mock.calls.length;
    touch('pointerMove', 1, 120);
    touch('pointerUp', 1, 120);
    expect(setWindow).toHaveBeenCalledTimes(calls);
  });

  it('ignores one touch and the mouse', () => {
    const { setWindow, touch } = plot();
    touch('pointerDown', 1, 180);
    touch('pointerMove', 1, 140);
    touch('pointerUp', 1, 140);
    touch('pointerDown', 1, 180, 'mouse');
    touch('pointerDown', 2, 220, 'mouse');
    touch('pointerMove', 2, 260, 'mouse');
    touch('pointerUp', 2, 260, 'mouse');
    expect(setWindow).not.toHaveBeenCalled();
  });
});
