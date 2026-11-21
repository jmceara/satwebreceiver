// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { decodeSpectrumFrame, type SpectrumFrame } from '../api/spectrumFrame';
import { encodeFrame, toneBins } from '../test/spectrumFixtures';
import {
  binOfFrequency,
  drawAxes,
  drawTrace,
  frameMaxLevel,
  frequencyLabel,
  frequencyOfX,
  frequencyTicks,
  frequencyWindow,
  isNearFullScale,
  niceStep,
  plotArea,
  powerTicks,
  ticks,
  traceOfFrame,
  xOfFrequency,
  yOfLevel,
  type DrawOptions,
  type PlotColors,
} from './spectrumPlot';

function frameOf(spec: Parameters<typeof encodeFrame>[0]): SpectrumFrame {
  const frame = decodeSpectrumFrame(encodeFrame(spec));
  if (frame === null) throw new Error('frame not decoded');
  return frame;
}

const COLORS: PlotColors = {
  trace: 'trace',
  fillTop: 'fillTop',
  fillBottom: 'fillBottom',
  grid: 'grid',
  axis: 'axis',
  label: 'label',
  background: 'background',
  marker: 'marker',
  peak: 'peak',
};

/** A canvas context that records what is drawn: the path points and the texts. */
function recordingContext() {
  const moves: [number, number][] = [];
  const lines: [number, number][] = [];
  const texts: string[] = [];
  const context = new Proxy(
    {},
    {
      get: (_target, property: string) => {
        switch (property) {
          case 'moveTo':
            return (x: number, y: number) => moves.push([x, y]);
          case 'lineTo':
            return (x: number, y: number) => lines.push([x, y]);
          case 'fillText':
            return (text: string) => texts.push(text);
          default:
            return () => undefined;
        }
      },
      set: () => true,
    },
  ) as unknown as CanvasRenderingContext2D;
  return { context, moves, lines, texts };
}

const OPTIONS: DrawOptions = {
  width: 652,
  height: 330,
  scale: { referenceDb: 0, rangeDb: 100 },
  colors: COLORS,
  formatNumber: (value, digits) => value.toFixed(digits),
  unitFrequency: 'MHz',
  unitPower: 'dBFS',
};

/** The highest point (smallest y) of the trace the context recorded. */
function highest(points: readonly (readonly [number, number])[]): readonly [number, number] {
  return points.reduce((best, point) => (point[1] < best[1] ? point : best));
}

describe('the axes mapping', () => {
  const area = plotArea(652, 330);
  const window = frequencyWindow(137_500_000, 2_400_000);

  it('puts the edges of the span on the edges of the plot and the center in the middle', () => {
    expect(xOfFrequency(area, window, window.startHz)).toBe(area.x);
    expect(xOfFrequency(area, window, window.endHz)).toBe(area.x + area.width);
    expect(xOfFrequency(area, window, 137_500_000)).toBe(area.x + area.width / 2);
  });

  it('is inverted by frequencyOfX', () => {
    for (const hertz of [136_300_000, 137_125_000, 138_699_999]) {
      expect(frequencyOfX(area, window, xOfFrequency(area, window, hertz))).toBeCloseTo(hertz, 3);
    }
  });

  it('puts the reference level at the top and the bottom of the range at the bottom', () => {
    const scale = { referenceDb: -10, rangeDb: 80 };
    expect(yOfLevel(area, scale, -10)).toBe(area.y);
    expect(yOfLevel(area, scale, -90)).toBe(area.y + area.height);
    expect(yOfLevel(area, scale, -50)).toBe(area.y + area.height / 2);
  });
});

describe('the ticks', () => {
  it('uses steps of 1, 2 or 5 times a power of ten', () => {
    expect(niceStep(2_400_000, 6)).toBe(500_000);
    expect(niceStep(100, 5)).toBe(20);
    expect(niceStep(140, 6)).toBe(20);
    expect(niceStep(1, 10)).toBeCloseTo(0.1, 12);
  });

  it('lists the multiples of the step inside the range, ascending', () => {
    expect(ticks(-100, 0, 5)).toEqual([-100, -80, -60, -40, -20, 0]);
    expect(frequencyTicks(frequencyWindow(137_500_000, 2_400_000), 6)).toEqual([
      136_500_000, 137_000_000, 137_500_000, 138_000_000, 138_500_000,
    ]);
    expect(powerTicks({ referenceDb: 0, rangeDb: 100 }, 5)).toEqual([-100, -80, -60, -40, -20, 0]);
    expect(ticks(5, 5, 4)).toEqual([]);
  });

  it('labels the frequency in megahertz with the decimals the step needs', () => {
    const format = (value: number, digits: number) => value.toFixed(digits);
    expect(frequencyLabel(137_500_000, 500_000, format)).toBe('137.5');
    expect(frequencyLabel(137_000_000, 1_000_000, format)).toBe('137');
    expect(frequencyLabel(137_125_000, 25_000, format)).toBe('137.125');
  });
});

describe('the frame measures', () => {
  it('finds the loudest bin, and the bin of a frequency', () => {
    const frame = frameOf({ bins: toneBins(16, 12, -20), centerHz: 100_000_000, spanHz: 1_600_000 });
    expect(frameMaxLevel(frame)).toBe(-20);
    // Bin i is at center + (i - 8) * 100 kHz.
    expect(binOfFrequency(frame, 100_000_000 + 4 * 100_000)).toBe(12);
    expect(binOfFrequency(frame, 100_000_000)).toBe(8);
    expect(binOfFrequency(frame, 90_000_000)).toBe(-1);
  });

  it('reports a frame near full scale only from the threshold', () => {
    expect(isNearFullScale(frameOf({ bins: toneBins(8, 3, -3.5) }))).toBe(false);
    expect(isNearFullScale(frameOf({ bins: toneBins(8, 3, -3) }))).toBe(true);
    expect(isNearFullScale(frameOf({ bins: toneBins(8, 3, 0) }))).toBe(true);
  });
});

describe('drawTrace', () => {
  it('draws a tone at the x of its frequency and the height of its level', () => {
    const frame = frameOf({ bins: toneBins(64, 48, -30), centerHz: 137_500_000, spanHz: 2_400_000 });
    const { context, moves, lines } = recordingContext();
    drawTrace(context, traceOfFrame(frame), OPTIONS);

    const area = plotArea(OPTIONS.width, OPTIONS.height);
    const window = frequencyWindow(frame.centerHz, frame.spanHz);
    // Bin 48 of 64 is 16 bins above the center: a quarter of the span.
    const toneHertz = 137_500_000 + 600_000;
    const peak = highest([...moves, ...lines]);
    expect(peak[0]).toBeCloseTo(xOfFrequency(area, window, toneHertz), 6);
    expect(peak[1]).toBeCloseTo(yOfLevel(area, OPTIONS.scale, -30), 6);
    // The first point is the first bin, at the left edge of the span.
    expect(moves[0]?.[0]).toBeCloseTo(xOfFrequency(area, window, window.startHz), 6);
  });

  it('moves the tone with the center frequency of the frame', () => {
    const tonePixelFrequency = (centerHz: number) => {
      const frame = frameOf({ bins: toneBins(64, 32, -30), centerHz, spanHz: 2_400_000 });
      const { context, moves, lines } = recordingContext();
      drawTrace(context, traceOfFrame(frame), OPTIONS);
      const area = plotArea(OPTIONS.width, OPTIONS.height);
      // The frequency the axis gives to the highest point of the trace.
      return frequencyOfX(area, frequencyWindow(centerHz, 2_400_000), highest([...moves, ...lines])[0]);
    };
    // The tone is at the center bin of the frame; the axis follows the center the frame carries.
    expect(tonePixelFrequency(137_500_000)).toBeCloseTo(137_500_000, 0);
    expect(tonePixelFrequency(137_912_500)).toBeCloseTo(137_912_500, 0);
  });

  it('follows the window shown: a zoomed view spreads the tone over more pixels', () => {
    const frame = frameOf({ bins: toneBins(64, 48, -30), centerHz: 137_500_000, spanHz: 2_400_000 });
    const { context, moves, lines } = recordingContext();
    const view = { startHz: 137_800_000, endHz: 138_400_000 };
    drawTrace(context, traceOfFrame(frame), OPTIONS, view);
    const area = plotArea(OPTIONS.width, OPTIONS.height);
    const peak = highest([...moves, ...lines]);
    expect(peak[0]).toBeCloseTo(xOfFrequency(area, view, 137_500_000 + 600_000), 6);
  });

  it('keeps a level far below the plot just under its bottom edge', () => {
    const { context, moves, lines } = recordingContext();
    drawTrace(context, { levels: Float32Array.of(-1000, -1000), centerHz: 1e6, spanHz: 1e5, fftBins: 2 }, OPTIONS);
    const area = plotArea(OPTIONS.width, OPTIONS.height);
    for (const [, y] of [...moves, ...lines]) expect(y).toBeLessThanOrEqual(area.y + area.height + area.height / OPTIONS.scale.rangeDb + 1e-6);
  });

  it('draws nothing without a frame and does not throw on a frame of one bin', () => {
    const empty = recordingContext();
    drawTrace(empty.context, null, OPTIONS);
    expect(empty.moves).toEqual([]);
    const one = recordingContext();
    drawTrace(one.context, traceOfFrame(frameOf({ bins: [100] })), { ...OPTIONS, fill: false });
    expect(one.moves).toHaveLength(1);
  });
});

describe('drawAxes', () => {
  it('writes the power labels, the frequency labels and the units', () => {
    const { context, texts } = recordingContext();
    drawAxes(context, frequencyWindow(137_500_000, 2_400_000), OPTIONS);
    expect(texts).toContain('-100');
    expect(texts).toContain('0');
    expect(texts).toContain('dBFS');
    expect(texts).toContain('MHz');
    expect(texts).toContain('137.5');
    expect(texts).toContain('138.0');
  });

  it('draws only the power axis while no frequency window is known', () => {
    const { context, texts } = recordingContext();
    drawAxes(context, null, OPTIONS);
    expect(texts).toContain('dBFS');
    expect(texts).not.toContain('MHz');
  });
});
