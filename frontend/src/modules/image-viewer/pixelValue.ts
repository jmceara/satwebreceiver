// SPDX-License-Identifier: GPL-3.0-or-later

import type { ProductCalibration } from '../../api/types';

/** The temperature of the freezing point of water in kelvin: the offset between kelvin and degrees Celsius. */
export const CELSIUS_OFFSET = 273.15;

/** The value of `count` in the table of the calibration; `null` where the product defines none. */
export function valueOfCount(calibration: ProductCalibration, count: number): number | null {
  if (!Number.isInteger(count) || count < 0) return null;
  return calibration.values[count] ?? null;
}

/** Whether the values are kelvin, so the readout also gives degrees Celsius. */
export function isKelvin(calibration: ProductCalibration): boolean {
  return calibration.unit === 'K';
}

/** Degrees Celsius of a temperature in kelvin. */
export function toCelsius(kelvin: number): number {
  return kelvin - CELSIUS_OFFSET;
}

/** The unit as written after a value: `1` is unitless and is written as nothing. */
export function unitLabel(calibration: ProductCalibration): string {
  return calibration.unit === '1' ? '' : calibration.unit;
}

/** Fraction digits of a value: the tables of the broadcast carry four decimals, a temperature needs two. */
export function valueDigits(calibration: ProductCalibration): number {
  return calibration.quantity === 'reflectance_factor' || unitLabel(calibration) === '' ? 4 : 2;
}
