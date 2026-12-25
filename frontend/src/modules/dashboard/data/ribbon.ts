// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The ribbon of the signal chain (task 414, geometry of the approved mockup): each stage starts with the ribbon full and leaves with the
 * share that passed on; what left goes out in a curve to its text. Pure geometry, from the boxes the page measured.
 */

/** The width of the full ribbon, pixels. */
export const FULL = 66;
/** The chain stands on its end when it is narrower than this. */
export const VERTICAL_BELOW = 940;
const GAP = 3;
const LANES = 4;

export interface StageBox {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  /** Where the room for the ribbon starts, from the top of the chain. */
  readonly ribbonTop: number;
  /** The texts of what left the stage: their corner and height. */
  readonly exits: readonly { readonly x: number; readonly y: number; readonly height: number }[];
}

export interface Exit {
  readonly kind: 'lost' | 'dropped';
  /** The part of what entered; `null` when it has no share: drawn thin and dashed, not to scale. */
  readonly share: number | null;
}

export interface RibbonStage {
  readonly body: string;
  readonly lanes: readonly string[];
  readonly exits: readonly { readonly kind: Exit['kind']; readonly line: string; readonly head: string; readonly width: number; readonly dashed: boolean }[];
}

const fixed = (value: number) => value.toFixed(1);

export function ribbonOf(box: StageBox, exits: readonly Exit[], vertical: boolean): RibbonStage {
  const shares = exits.map((exit) => exit.share ?? 0);
  const total = Math.min(1, shares.reduce((sum, value) => sum + value, 0));
  const length = vertical ? box.height : box.width;
  const left = FULL * (1 - total);
  const turn = length * 0.34;
  const end = length * 0.52;
  const across = vertical ? box.x + 16 : box.ribbonTop + 14;
  const point = (along: number, cross: number) => (vertical ? `${fixed(across + cross)} ${fixed(box.y + along)}` : `${fixed(box.x + along)} ${fixed(across + cross)}`);
  const middle = (turn + end) / 2;
  const body = `M${point(GAP, 0)}L${point(length - GAP, 0)}L${point(length - GAP, left)}L${point(end, left)}C${point(middle, left)} ${point(middle, FULL)} ${point(turn, FULL)}L${point(GAP, FULL)}Z`;
  const lanes = Array.from({ length: LANES }, (_, index) => {
    const start = (FULL * (index + 0.5)) / LANES;
    const stop = start * (1 - total);
    return `M${point(GAP + 2, start)}L${point(turn, start)}C${point(middle, start)} ${point(middle, stop)} ${point(end, stop)}L${point(length - GAP - 2, stop)}`;
  });
  let edge = FULL;
  const first = box.exits[0];
  const drawn = exits.flatMap((exit, index) => {
    const text = box.exits[index];
    if (text === undefined) return [];
    const thick = Math.min(edge, (shares[index] ?? 0) * FULL);
    const width = Math.max(1.6, thick);
    const from = edge - thick / 2;
    edge -= thick;
    let line: string;
    let head: string;
    if (vertical) {
      const y = text.y + Math.min(text.height, 18) / 2;
      const x = text.x - 12;
      line = `M${fixed(across + from)} ${fixed(box.y + turn * 0.7)}C${fixed(across + from)} ${fixed(y - 6)} ${fixed(across + from + 4)} ${fixed(y)} ${fixed(x)} ${fixed(y)}`;
      head = `M${fixed(x)} ${fixed(y - 6)}l8 6l-8 6z`;
    } else {
      const x = box.x + length * (index === 0 ? 0.62 : 0.86);
      const bottom = (first ?? text).y - 10;
      const half = 6 + width / 4;
      line = `M${fixed(box.x + turn * 0.6)} ${fixed(across + from)}C${fixed(x - 6)} ${fixed(across + from)} ${fixed(x)} ${fixed(across + from + 8)} ${fixed(x)} ${fixed(bottom - 8)}`;
      head = `M${fixed(x - half)} ${fixed(bottom - 9)}l${fixed(half)} 9l${fixed(half)} -9z`;
    }
    return [{ kind: exit.kind, line, head, width, dashed: thick === 0 }];
  });
  return { body, lanes, exits: drawn };
}
