// SPDX-License-Identifier: GPL-3.0-or-later

/** What the Simple mode changes of the watermark (task 452): on or off, a name, the time, the corner and the size. */

type Json = Record<string, unknown>;

export const CORNERS = ['topLeft', 'topRight', 'bottomLeft', 'bottomRight'] as const;
export type Corner = (typeof CORNERS)[number];
export const SIZES = { small: 0.028, medium: 0.036, large: 0.048 } as const;
export type Size = keyof typeof SIZES;

export interface SimpleMark {
  readonly on: boolean;
  /** The mark uses what this screen does not have: it is only turned on and off here. */
  readonly advanced: boolean;
  readonly name: string;
  readonly when: boolean;
  readonly corner: Corner;
  readonly size: Size;
}

const TIME = '{time}';
const BOX = { width: 0.6, height: 0.14, margin: 0.01 };
const EDGE = 0.02;

const object = (value: unknown): Json => (typeof value === 'object' && value !== null ? (value as Json) : {});

export function placementOf(corner: Corner) {
  const left = corner === 'topLeft' || corner === 'bottomLeft';
  const top = corner === 'topLeft' || corner === 'topRight';
  return { ...BOX, x: left ? EDGE : 1 - EDGE - BOX.width, y: top ? EDGE : 1 - EDGE - BOX.height, anchor: corner };
}

const sameBox = (placement: Json, corner: Corner) => {
  const made = placementOf(corner);
  return placement['anchor'] === made.anchor && (['x', 'y', 'width', 'height'] as const).every((key) => Math.abs(Number(placement[key]) - made[key]) < 0.001);
};

export function readMark(watermark: unknown): SimpleMark {
  const mark = object(watermark);
  const text = object(mark['text']);
  const placement = object(mark['placement']);
  const content = typeof text['content'] === 'string' ? text['content'] : '';
  const lines = content === '' ? [] : content.split('\n');
  const when = lines.at(-1) === TIME;
  const written = when ? lines.slice(0, -1) : lines;
  const name = written.join(' ');
  const corner = CORNERS.find((candidate) => sameBox(placement, candidate));
  const otherField = /(^|[^{])\{[^{}]*\}/.test(name);
  const advanced =
    (typeof mark['mode'] === 'string' && mark['mode'] !== 'text') ||
    object(mark['repeat'])['enabled'] === true ||
    (content !== '' && (corner === undefined || written.length > 1 || otherField));
  const size = (Object.keys(SIZES) as Size[]).find((key) => SIZES[key] === Number(text['size'])) ?? 'medium';
  return {
    on: typeof mark['scope'] === 'string' && mark['scope'] !== 'off',
    advanced,
    name: advanced ? '' : name.replaceAll('{{', '{').replaceAll('}}', '}'),
    when: content === '' ? true : when,
    corner: corner ?? 'bottomRight',
    size,
  };
}

/** The lines of the mark as the person reads them; empty when there is nothing to write. */
export const markLines = (mark: SimpleMark, time: string): readonly string[] => [mark.name.trim(), mark.when ? time : ''].filter((line) => line !== '');

/** The station's `watermark` with the answers of this screen; everything else it says is kept. */
export function markedWith(watermark: unknown, mark: SimpleMark): Json {
  const stored = object(watermark);
  const before = readMark(watermark);
  const scope = !mark.on ? 'off' : before.on ? stored['scope'] : 'all';
  if (before.advanced || !mark.on) return { ...stored, scope };
  const name = mark.name.trim().replaceAll('{', '{{').replaceAll('}', '}}');
  return {
    ...stored,
    scope,
    mode: 'text',
    text: { ...object(stored['text']), content: [name, mark.when ? TIME : ''].filter((line) => line !== '').join('\n'), size: SIZES[mark.size] },
    placement: placementOf(mark.corner),
  };
}
