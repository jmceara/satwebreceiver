// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import type { SpectrumFrame } from '../../api/spectrumFrame';
import {
  DEFAULT_CUSTOM_COLORS,
  DEFAULT_PALETTE,
  PALETTES,
  isHexColor,
  type CustomColors,
  type PaletteName,
} from '../../components/spectrumPalette';
import { frameMaxLevel, RANGE_LIMITS, REFERENCE_LIMITS, type PowerScale } from '../../components/spectrumPlot';
import { DEFAULT_SMOOTHING, SMOOTHING_LIMITS, type Smoothing } from '../../components/spectrumSmoothing';
import {
  clampRange,
  COLOR_MAPS,
  DEFAULT_COLOR_MAP,
  DEFAULT_LEVEL_RANGE,
  DEFAULT_LINE_HEIGHT,
  DEFAULT_ROW_RATE,
  LINE_HEIGHT_CHOICES,
  ROW_RATE_CHOICES,
  type ColorMapName,
  type LevelRange,
} from '../../components/waterfallPlot';
import { binLevelDb } from '../../api/spectrumFrame';

/**
 * How this browser draws the spectrum and the waterfall: the operator's choices of the display dialog, kept in the
 * browser (they change no station setting and no other screen). A stored value that is not valid is replaced by its
 * default, field by field.
 */
export interface DisplaySettings {
  readonly scale: PowerScale;
  readonly smoothing: Smoothing;
  readonly palette: PaletteName;
  readonly customColors: CustomColors;
  readonly fill: boolean;
  readonly colorMap: ColorMapName;
  readonly levels: LevelRange;
  /** The waterfall levels follow the spectrum scale (bottom of the plot to its top). */
  readonly levelsFollowScale: boolean;
  /** Waterfall rows per second (`0`: every frame). */
  readonly rowsPerSecond: number;
  readonly lineHeight: number;
  /** The operator chose the scale and levels (or accepted an automatic fit): no automatic fit on the first frames. */
  readonly scaleChosen: boolean;
}

export const DEFAULT_DISPLAY: DisplaySettings = {
  scale: { referenceDb: -20, rangeDb: 80 },
  smoothing: DEFAULT_SMOOTHING,
  palette: DEFAULT_PALETTE,
  customColors: DEFAULT_CUSTOM_COLORS,
  fill: true,
  colorMap: DEFAULT_COLOR_MAP,
  levels: DEFAULT_LEVEL_RANGE,
  levelsFollowScale: false,
  rowsPerSecond: DEFAULT_ROW_RATE,
  lineHeight: DEFAULT_LINE_HEIGHT,
  scaleChosen: false,
};

export const DISPLAY_STORAGE_KEY = 'swr.spectrum.display.v1';

type Loose = Record<string, unknown>;
const isObject = (value: unknown): value is Loose => typeof value === 'object' && value !== null && !Array.isArray(value);
const isNumber = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value);

function scaleOf(value: unknown): PowerScale {
  if (!isObject(value) || !isNumber(value.referenceDb) || !isNumber(value.rangeDb)) return DEFAULT_DISPLAY.scale;
  if (value.referenceDb < REFERENCE_LIMITS.min || value.referenceDb > REFERENCE_LIMITS.max) return DEFAULT_DISPLAY.scale;
  if (value.rangeDb < RANGE_LIMITS.min || value.rangeDb > RANGE_LIMITS.max) return DEFAULT_DISPLAY.scale;
  return { referenceDb: value.referenceDb, rangeDb: value.rangeDb };
}

function smoothingOf(value: unknown): Smoothing {
  const inLimits = (v: unknown) => isNumber(v) && v >= SMOOTHING_LIMITS.min && v <= SMOOTHING_LIMITS.max;
  if (!isObject(value) || !inLimits(value.attackMs) || !inLimits(value.decayMs)) return DEFAULT_DISPLAY.smoothing;
  const { attackMs, decayMs } = value as { attackMs: number; decayMs: number };
  return { attackMs, decayMs };
}

function colorsOf(value: unknown): CustomColors {
  if (!isObject(value)) return DEFAULT_CUSTOM_COLORS;
  const pick = (name: keyof CustomColors) => {
    const candidate = value[name];
    return isHexColor(candidate) ? candidate : DEFAULT_CUSTOM_COLORS[name];
  };
  return { background: pick('background'), grid: pick('grid'), label: pick('label'), trace: pick('trace'), fill: pick('fill') };
}

function levelsOf(value: unknown): LevelRange {
  if (!isObject(value) || !isNumber(value.minDb) || !isNumber(value.maxDb)) return DEFAULT_DISPLAY.levels;
  return clampRange({ minDb: value.minDb, maxDb: value.maxDb }, 'min');
}

/** The settings a stored value describes; anything missing or not valid takes its default. */
export function parseDisplay(value: unknown): DisplaySettings {
  if (!isObject(value)) return DEFAULT_DISPLAY;
  const oneOf = <T>(choices: readonly T[], candidate: unknown, fallback: T): T =>
    choices.includes(candidate as T) ? (candidate as T) : fallback;
  return {
    scale: scaleOf(value.scale),
    smoothing: smoothingOf(value.smoothing),
    palette: oneOf(PALETTES, value.palette, DEFAULT_DISPLAY.palette),
    customColors: colorsOf(value.customColors),
    fill: typeof value.fill === 'boolean' ? value.fill : DEFAULT_DISPLAY.fill,
    colorMap: oneOf(COLOR_MAPS, value.colorMap, DEFAULT_DISPLAY.colorMap),
    levels: levelsOf(value.levels),
    levelsFollowScale: typeof value.levelsFollowScale === 'boolean' ? value.levelsFollowScale : DEFAULT_DISPLAY.levelsFollowScale,
    rowsPerSecond: oneOf<number>(ROW_RATE_CHOICES, value.rowsPerSecond, DEFAULT_DISPLAY.rowsPerSecond),
    lineHeight: oneOf<number>(LINE_HEIGHT_CHOICES, value.lineHeight, DEFAULT_DISPLAY.lineHeight),
    scaleChosen: value.scaleChosen === true,
  };
}

function load(): DisplaySettings {
  try {
    const text = window.localStorage.getItem(DISPLAY_STORAGE_KEY);
    return text === null ? DEFAULT_DISPLAY : parseDisplay(JSON.parse(text));
  } catch {
    return DEFAULT_DISPLAY;
  }
}

function store(settings: DisplaySettings): void {
  try {
    window.localStorage.setItem(DISPLAY_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // A browser that keeps nothing still draws with the settings of this visit.
  }
}

/** The display settings of this browser and a function that changes some of them (and keeps them). */
export function useDisplaySettings(): [DisplaySettings, (change: Partial<DisplaySettings>) => void] {
  const [settings, setSettings] = useState<DisplaySettings>(load);
  const change = useCallback((next: Partial<DisplaySettings>) => {
    setSettings((previous) => {
      const merged = { ...previous, ...next };
      store(merged);
      return merged;
    });
  }, []);
  return [settings, change];
}

/** The waterfall levels in force: the spectrum scale when they follow it. */
export function waterfallLevels(settings: DisplaySettings): LevelRange {
  if (!settings.levelsFollowScale) return settings.levels;
  return clampRange({ minDb: settings.scale.referenceDb - settings.scale.rangeDb, maxDb: settings.scale.referenceDb }, 'max');
}

/** The median level of a frame, dBFS: the noise floor when the server gives none. */
function medianLevel(frame: SpectrumFrame): number {
  const values = Array.from(frame.bins).sort((a, b) => a - b);
  return binLevelDb(frame, values[Math.floor(values.length / 2)] ?? 0);
}

/**
 * The scale and the waterfall levels that fit a frame, like the automatic range of a desktop receiver: the top of
 * the plot 10 dB above the peak (rounded up to 10 dB), its bottom 20 dB under the noise floor (rounded down to
 * 10 dB); the waterfall from 5 dB under the noise to between 20 and 50 dB above it, so the noise is deep blue and a
 * signal stands out.
 */
export function autoScale(frame: SpectrumFrame): { scale: PowerScale; levels: LevelRange } {
  const noise = frame.noiseFloorDb ?? medianLevel(frame);
  const peak = Math.max(noise, frameMaxLevel(frame));
  const top = Math.min(REFERENCE_LIMITS.max, Math.max(REFERENCE_LIMITS.min, Math.ceil((peak + 10) / 10) * 10));
  const bottom = Math.floor((noise - 20) / 10) * 10;
  const rangeDb = Math.min(RANGE_LIMITS.max, Math.max(RANGE_LIMITS.min, top - bottom));
  const above = Math.min(50, Math.max(20, peak - noise));
  const levels = clampRange({ minDb: Math.round(noise - 5), maxDb: Math.round(noise + above) }, 'min');
  return { scale: { referenceDb: top, rangeDb }, levels };
}
