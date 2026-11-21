// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { decodeSpectrumFrame, type SpectrumFrame } from '../api/spectrumFrame';
import { encodeFrame } from '../test/spectrumFixtures';
import { customPlotColors, isHexColor, plotColorsOf, RECEIVER_COLORS, DEFAULT_CUSTOM_COLORS } from './spectrumPalette';
import { presetOf, SMOOTHING_PRESETS, TraceSmoother } from './spectrumSmoothing';
import { PlotView, viewWindow } from './plotView';

function frameOf(bins: number[], extra: { centerHz?: number; spanHz?: number } = {}): SpectrumFrame {
  const frame = decodeSpectrumFrame(encodeFrame({ bins, ...extra }));
  if (frame === null) throw new Error('frame not decoded');
  return frame;
}

describe('the trace smoother', () => {
  it('starts at the first frame and moves toward the next one with the attack or the decay', () => {
    const smoother = new TraceSmoother();
    // Floor -120 dB, step 0.5 dB: 100 is -70 dB, 140 is -50 dB.
    smoother.setFrame(frameOf([100, 100]));
    expect(Array.from(smoother.levels)).toEqual([-70, -70]);
    smoother.setFrame(frameOf([140, 60]));
    // One attack time constant: 63 % of the rise; the fall is slower.
    expect(smoother.step(100, { attackMs: 100, decayMs: 1000 })).toBe(true);
    expect(smoother.levels[0]).toBeCloseTo(-70 + 20 * (1 - Math.exp(-1)), 4);
    expect(smoother.levels[1]).toBeCloseTo(-70 - 20 * (1 - Math.exp(-0.1)), 4);
  });

  it('settles on the target and stops asking for a redraw', () => {
    const smoother = new TraceSmoother();
    smoother.setFrame(frameOf([100]));
    smoother.setFrame(frameOf([140]));
    for (let i = 0; i < 200; i += 1) smoother.step(50, SMOOTHING_PRESETS.medium);
    expect(smoother.levels[0]).toBeCloseTo(-50, 6);
    const version = smoother.version;
    expect(smoother.step(50, SMOOTHING_PRESETS.medium)).toBe(false);
    expect(smoother.version).toBe(version);
  });

  it('jumps to the frame with the smoothing off, and at once when the frame changes geometry', () => {
    const off = new TraceSmoother();
    off.setFrame(frameOf([100]));
    off.setFrame(frameOf([140]));
    off.step(16, SMOOTHING_PRESETS.off);
    expect(off.levels[0]).toBe(-50);

    const retuned = new TraceSmoother();
    retuned.setFrame(frameOf([100], { centerHz: 137_000_000 }));
    retuned.setFrame(frameOf([140], { centerHz: 138_000_000 }));
    expect(retuned.levels[0]).toBe(-50);
    expect(retuned.centerHz).toBe(138_000_000);
    retuned.setFrame(frameOf([100, 100, 100]));
    expect(retuned.levels).toHaveLength(3);
  });

  it('names its presets', () => {
    expect(presetOf(SMOOTHING_PRESETS.light)).toBe('light');
    expect(presetOf({ attackMs: 1, decayMs: 2 })).toBe('custom');
  });
});

describe('the plot colors', () => {
  it('gives the receiver scheme whatever the theme, and the custom colors with a faded fill', () => {
    expect(plotColorsOf('receiver', DEFAULT_CUSTOM_COLORS, document.body)).toBe(RECEIVER_COLORS);
    const custom = customPlotColors({ ...DEFAULT_CUSTOM_COLORS, fill: '#112233', trace: '#ffffff' });
    expect(custom.trace).toBe('#ffffff');
    expect(custom.fillTop).toBe('#112233d9');
    expect(custom.fillBottom).toBe('#1122334d');
  });

  it('accepts only #rrggbb colors', () => {
    expect(isHexColor('#a1B2c3')).toBe(true);
    expect(isHexColor('red')).toBe(false);
    expect(isHexColor('#abc')).toBe(false);
    expect(isHexColor(3)).toBe(false);
  });
});

describe('the shared view', () => {
  const full = { startHz: 100_000_000, endHz: 102_000_000 };

  it('moves the window by the pan, then zooms it', () => {
    const view = new PlotView();
    expect(viewWindow(full, view)).toEqual(full);
    view.setPan(-500_000);
    expect(viewWindow(full, view)).toEqual({ startHz: 99_500_000, endHz: 101_500_000 });
    view.setPan(0);
    view.setZoom({ factor: 4, position: 0.5 });
    const zoomed = viewWindow(full, view);
    expect((zoomed?.endHz ?? 0) - (zoomed?.startHz ?? 0)).toBeCloseTo(500_000);
    expect(viewWindow(null, view)).toBeNull();
  });

  it('changes its version only when something changes', () => {
    const view = new PlotView();
    const start = view.version;
    view.setPan(0);
    view.setZoom({ factor: 1, position: 0.5 });
    expect(view.version).toBe(start);
    view.setPan(10);
    expect(view.version).toBe(start + 1);
  });
});
