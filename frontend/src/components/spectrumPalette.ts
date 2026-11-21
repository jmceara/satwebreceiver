// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Colours of the spectrum and waterfall plots. Three schemes: the dark plot of a desktop SDR receiver (the default),
 * the interface theme (read from the `--spectrum-*` tokens), and colours the operator picks. A colour here encodes a
 * level or a scale of a plot, so the receiver scheme is the same in both themes.
 */

/** Colours of the plot, in any CSS colour syntax the canvas accepts. */
export interface PlotColors {
  readonly background: string;
  readonly grid: string;
  readonly axis: string;
  readonly label: string;
  readonly trace: string;
  /** Fill under the trace at the top of the plot (strong levels) ... */
  readonly fillTop: string;
  /** ... and at its bottom (the noise). */
  readonly fillBottom: string;
  readonly marker: string;
  readonly peak: string;
}

export type PaletteName = 'receiver' | 'theme' | 'custom';
export const PALETTES: readonly PaletteName[] = ['receiver', 'theme', 'custom'];
export const DEFAULT_PALETTE: PaletteName = 'receiver';

/** The dark plot of a desktop SDR receiver: a light trace over a blue gradient on a near-black background. */
export const RECEIVER_COLORS: PlotColors = {
  background: '#070b16',
  grid: '#1f2a40',
  axis: '#3a4660',
  label: '#b8c2d6',
  trace: '#eef3ff',
  fillTop: 'rgba(70, 150, 255, 0.85)',
  fillBottom: 'rgba(20, 50, 140, 0.30)',
  marker: '#ffb020',
  peak: '#ff6b5a',
};

/** The colours an operator picks, as `#rrggbb` (what a colour input gives). */
export interface CustomColors {
  readonly background: string;
  readonly grid: string;
  readonly label: string;
  readonly trace: string;
  readonly fill: string;
}

export const DEFAULT_CUSTOM_COLORS: CustomColors = {
  background: '#070b16',
  grid: '#1f2a40',
  label: '#b8c2d6',
  trace: '#eef3ff',
  fill: '#4696ff',
};

const HEX = /^#[0-9a-f]{6}$/i;

/** Whether a value is a `#rrggbb` colour. */
export function isHexColor(value: unknown): value is string {
  return typeof value === 'string' && HEX.test(value);
}

/** The plot colours of the operator's choice: the fill is the chosen colour, strong at the top and faint at the bottom. */
export function customPlotColors(custom: CustomColors): PlotColors {
  return {
    background: custom.background,
    grid: custom.grid,
    axis: custom.grid,
    label: custom.label,
    trace: custom.trace,
    fillTop: `${custom.fill}d9`,
    fillBottom: `${custom.fill}4d`,
    marker: RECEIVER_COLORS.marker,
    peak: RECEIVER_COLORS.peak,
  };
}

/** Colours of the plot, read from the `--spectrum-*` tokens of the active theme. */
export function themePlotColors(element: Element): PlotColors {
  const style = getComputedStyle(element);
  const read = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  return {
    trace: read('--spectrum-trace', 'currentColor'),
    fillTop: read('--spectrum-fill-top', 'rgba(128,128,128,.4)'),
    fillBottom: read('--spectrum-fill-bottom', 'rgba(128,128,128,.1)'),
    grid: read('--spectrum-grid', 'rgba(128,128,128,.3)'),
    axis: read('--spectrum-axis', 'currentColor'),
    label: read('--spectrum-label', 'currentColor'),
    background: read('--spectrum-background', 'transparent'),
    marker: read('--spectrum-marker', 'currentColor'),
    peak: read('--spectrum-peak', 'currentColor'),
  };
}

/** The colours of a scheme; the theme scheme reads the tokens on `element`. */
export function plotColorsOf(palette: PaletteName, custom: CustomColors, element: Element): PlotColors {
  if (palette === 'theme') return themePlotColors(element);
  if (palette === 'custom') return customPlotColors(custom);
  return RECEIVER_COLORS;
}
