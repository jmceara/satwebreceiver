// SPDX-License-Identifier: GPL-3.0-or-later

const KIB = 1024;
const MIB = KIB * 1024;
const GIB = MIB * 1024;
const TIB = GIB * 1024;

/**
 * A size in bytes with a binary unit (`KiB`, `MiB`, `GiB`, `TiB`), formatted for the language: one
 * decimal for GiB and TiB, none below. The unit symbols are not translated.
 */
export function formatBytes(
  value: number,
  formatNumber: (value: number, options?: Intl.NumberFormatOptions) => string,
): string {
  const whole = { maximumFractionDigits: 0 };
  const one = { maximumFractionDigits: 1 };
  if (value >= TIB) return `${formatNumber(value / TIB, one)} TiB`;
  if (value >= GIB) return `${formatNumber(value / GIB, one)} GiB`;
  if (value >= MIB) return `${formatNumber(value / MIB, whole)} MiB`;
  if (value >= KIB) return `${formatNumber(value / KIB, whole)} KiB`;
  return `${formatNumber(value, whole)} B`;
}
