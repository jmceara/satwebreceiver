// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { accessibilityViolations } from '../test/axe';
import { TestProviders } from '../test/providers';
import { WatermarkStage } from './WatermarkStage';
import type { Rect } from './watermarkGeometry';

const START: Rect = { x: 0.4, y: 0.4, width: 0.2, height: 0.1 };

/** Every rectangle the stage reported, in order. */
const reported: Rect[] = [];
const latestRect = (): Rect => reported.at(-1) ?? START;

function Harness({ aspect = 16 / 9, lockShape = true, margin = 0.02 }: { aspect?: number; lockShape?: boolean; margin?: number }) {
  const [rect, setRect] = useState(START);
  return (
    <TestProviders language="en">
      <WatermarkStage
        rect={rect}
        onChange={(next) => {
          reported.push(next);
          setRect(next);
        }} aspect={aspect} imageSrc="data:image/png;base64,AAAA" margin={margin} lockShape={lockShape} busy={false} />
    </TestProviders>
  );
}

function pointer(target: Element, type: string, x: number, y: number, kind = 'mouse', shift = false, id = 1) {
  const event = new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true, cancelable: true, shiftKey: shift });
  Object.defineProperty(event, 'pointerId', { value: id });
  Object.defineProperty(event, 'pointerType', { value: kind });
  act(() => {
    target.dispatchEvent(event);
  });
}

const announced = (): HTMLElement => {
  const found = document.querySelector<HTMLElement>('.wm-stage [role="status"]');
  if (found === null) throw new Error('no announcement');
  return found;
};
const frame = () => screen.getByRole('group', { name: 'Area of the mark' });
const handle = (name: string) => {
  const found = frame().querySelector(`[data-handle="${name}"]`);
  if (found === null) throw new Error(name);
  return found;
};

beforeEach(() => {
  reported.length = 0;
  // The stage is 800 x 450 CSS pixels.
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 450));
  Object.defineProperty(HTMLElement.prototype, 'setPointerCapture', { value: vi.fn(), configurable: true });
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('the stage of the watermark editor', () => {
  it('moves the rectangle by dragging it, in fractions of the image', () => {
    render(<Harness />);
    pointer(frame(), 'pointerdown', 400, 225);
    pointer(frame(), 'pointermove', 480, 270);
    // 80 of 800 and 45 of 450 pixels: a tenth of each axis.
    expect(latestRect().x).toBeCloseTo(0.5, 2);
    expect(latestRect().y).toBeCloseTo(0.5, 2);
    expect(latestRect().width).toBe(0.2);
    pointer(frame(), 'pointerup', 480, 270);
    expect(announced()).toHaveTextContent('Area at 50% from the left and 50% from the top, 20% wide and 10% high.');
  });

  it('keeps the rectangle inside the image whatever the pointer does', () => {
    render(<Harness />);
    pointer(frame(), 'pointerdown', 400, 225);
    pointer(frame(), 'pointermove', 9000, 9000);
    expect(latestRect().x + latestRect().width).toBeLessThanOrEqual(1);
    expect(latestRect().y + latestRect().height).toBeLessThanOrEqual(1);
    pointer(frame(), 'pointermove', -9000, -9000);
    // The left edge snaps to the safe margin (2 % of the height, a thinner band across the wide image); the top is out of its reach.
    expect(latestRect().x).toBeCloseTo(0.02 / (16 / 9), 3);
    expect(latestRect().y).toBe(0);
  });

  it('snaps to the centre and shows the guide until the pointer is released', () => {
    const { container } = render(<Harness />);
    pointer(frame(), 'pointerdown', 400, 225);
    // 4 pixels right of where the centre of the rectangle is on the centre of the image: within the threshold.
    pointer(frame(), 'pointermove', 404, 225);
    expect(latestRect().x + latestRect().width / 2).toBeCloseTo(0.5, 2);
    expect(container.querySelector('.wm-guide-x')).not.toBeNull();
    pointer(frame(), 'pointerup', 404, 225);
    expect(container.querySelector('.wm-guide-x')).toBeNull();
  });

  it('resizes by a handle with the shape kept, and free with Shift', () => {
    render(<Harness />);
    pointer(handle('se'), 'pointerdown', 480, 225);
    pointer(handle('se'), 'pointermove', 560, 225);
    expect(latestRect().x).toBe(0.4);
    expect(latestRect().width).toBeCloseTo(0.3, 2);
    expect(latestRect().height).toBeCloseTo(0.15, 2);
    pointer(handle('se'), 'pointerup', 560, 225);
    // Shift toggles the lock: the height does not follow.
    pointer(handle('se'), 'pointerdown', 560, 270);
    pointer(handle('se'), 'pointermove', 640, 270, 'mouse', true);
    expect(latestRect().width).toBeCloseTo(0.4, 2);
    expect(latestRect().height).toBeCloseTo(0.15, 2);
  });

  it('resizes free when the lock is off and never below the least side', () => {
    render(<Harness lockShape={false} />);
    pointer(handle('e'), 'pointerdown', 480, 225);
    pointer(handle('e'), 'pointermove', -5000, 225);
    expect(latestRect().width).toBeCloseTo(0.02, 3);
    expect(latestRect().height).toBeCloseTo(0.1, 3);
  });

  it('is the same fractions whatever the size of the stage', () => {
    for (const [width, height] of [[400, 225], [1600, 900]] as const) {
      vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, width, height));
      const { unmount } = render(<Harness />);
      pointer(frame(), 'pointerdown', width / 2, height / 2);
      pointer(frame(), 'pointermove', width / 2 + width * 0.1, height / 2);
      expect(latestRect().x).toBeCloseTo(0.5, 2);
      pointer(frame(), 'pointerup', 0, 0);
      unmount();
    }
  });

  it('takes touch and pen pointers like the mouse', () => {
    render(<Harness />);
    for (const kind of ['touch', 'pen']) {
      pointer(frame(), 'pointerdown', 400, 225, kind);
      pointer(frame(), 'pointermove', 440, 225, kind);
      pointer(frame(), 'pointerup', 440, 225, kind);
    }
    expect(latestRect().x).toBeGreaterThan(0.4);
    // Another button of the mouse does not start a drag.
    const before = latestRect();
    const event = new MouseEvent('pointerdown', { clientX: 0, clientY: 0, button: 2, bubbles: true });
    Object.defineProperty(event, 'pointerType', { value: 'mouse' });
    act(() => {
      frame().dispatchEvent(event);
    });
    pointer(frame(), 'pointermove', 700, 400);
    expect(latestRect()).toEqual(before);
  });

  it('is operated by the keyboard with an announcement', () => {
    render(<Harness />);
    fireEvent.keyDown(frame(), { key: 'ArrowRight' });
    expect(latestRect().x).toBeCloseTo(0.405, 3);
    expect(announced()).toHaveTextContent('40.5% from the left');
    fireEvent.keyDown(frame(), { key: 'ArrowDown', ctrlKey: true });
    expect(latestRect().y).toBeCloseTo(0.45, 3);
    fireEvent.keyDown(frame(), { key: 'ArrowRight', shiftKey: true });
    expect(latestRect().width).toBeCloseTo(0.205, 3);
    expect(announced()).toHaveTextContent('20.5% wide');
    const before = latestRect();
    fireEvent.keyDown(frame(), { key: 'a' });
    expect(latestRect()).toBe(before);
    // At the edge the rectangle stays inside.
    for (let i = 0; i < 20; i += 1) fireEvent.keyDown(frame(), { key: 'ArrowLeft', ctrlKey: true });
    expect(latestRect().x).toBe(0);
  });

  it('is a focusable group named for assistive technology and passes the accessibility checks', async () => {
    const { container } = render(<Harness />);
    expect(frame()).toHaveAttribute('tabindex', '0');
    expect(frame()).toHaveAttribute('aria-describedby');
    expect(screen.getByAltText('A synthetic sample image with the watermark drawn by the station')).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});
