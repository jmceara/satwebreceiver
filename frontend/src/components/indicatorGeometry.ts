// SPDX-License-Identifier: GPL-3.0-or-later

/** Geometry shared by the pointing indicators (compass, elevation gauge, skew): angles to SVG coordinates. */

/** A number written for an SVG attribute: at most two decimals, never `-0`. */
export function svgNumber(value: number): number {
  const rounded = Math.round(value * 100) / 100;
  return Object.is(rounded, -0) ? 0 : rounded;
}

/** An angle brought into [0, 360). */
export function normalizeDegrees(value: number): number {
  const wrapped = value % 360;
  return wrapped < 0 ? wrapped + 360 : wrapped;
}

/** The shortest signed turn from `from` to `to`, in (-180, 180]; positive is clockwise. */
export function shortestTurnDegrees(from: number, to: number): number {
  const delta = normalizeDegrees(to - from);
  return delta > 180 ? delta - 360 : delta;
}

export interface Point {
  readonly x: number;
  readonly y: number;
}

/** A point on a circle seen as a compass: 0° up, clockwise. */
export function compassPoint(centre: Point, radius: number, azimuthDeg: number): Point {
  const angle = (azimuthDeg * Math.PI) / 180;
  return { x: svgNumber(centre.x + radius * Math.sin(angle)), y: svgNumber(centre.y - radius * Math.cos(angle)) };
}

/** A point on a quarter dial: 0° to the right (the horizon), 90° up (the zenith). */
export function elevationPoint(centre: Point, radius: number, elevationDeg: number): Point {
  const angle = (elevationDeg * Math.PI) / 180;
  return { x: svgNumber(centre.x + radius * Math.cos(angle)), y: svgNumber(centre.y - radius * Math.sin(angle)) };
}

/**
 * The path of a ring segment between two radii. `from` and `to` are angles in the dial's own direction;
 * `point` turns an angle and a radius into a coordinate; `clockwise` says whether growing angles run
 * clockwise on the screen (a compass) or counter-clockwise (an elevation dial).
 */
export function ringSegmentPath(
  point: (radius: number, angle: number) => Point,
  inner: number,
  outer: number,
  from: number,
  to: number,
  clockwise: boolean,
): string {
  const large = Math.abs(to - from) > 180 ? 1 : 0;
  const sweep = clockwise ? 1 : 0;
  const a = point(outer, from);
  const b = point(outer, to);
  const c = point(inner, to);
  const d = point(inner, from);
  return [
    `M ${String(a.x)} ${String(a.y)}`,
    `A ${String(outer)} ${String(outer)} 0 ${String(large)} ${String(sweep)} ${String(b.x)} ${String(b.y)}`,
    `L ${String(c.x)} ${String(c.y)}`,
    `A ${String(inner)} ${String(inner)} 0 ${String(large)} ${String(1 - sweep)} ${String(d.x)} ${String(d.y)}`,
    'Z',
  ].join(' ');
}
