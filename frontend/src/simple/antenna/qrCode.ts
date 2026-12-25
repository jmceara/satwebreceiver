// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The QR code of an address (ISO/IEC 18004), for the one use of the Simple mode: bytes, error correction level L, versions 1
 * to 5, which have a single block. No component state and no JSX.
 */

/** Data and error correction codewords of versions 1 to 5 at level L. */
const VERSIONS = [
  { data: 19, correction: 7 },
  { data: 34, correction: 10 },
  { data: 55, correction: 15 },
  { data: 80, correction: 20 },
  { data: 108, correction: 26 },
] as const;

/** The longest text, in bytes. */
export const QR_LONGEST = 106;

const EXP: number[] = [];
const LOG: number[] = [];
for (let power = 0, value = 1; power < 255; power += 1) {
  EXP[power] = value;
  LOG[value] = power;
  value <<= 1;
  if (value > 255) value ^= 0x11d;
}
const multiply = (a: number, b: number) => (a === 0 || b === 0 ? 0 : (EXP[((LOG[a] ?? 0) + (LOG[b] ?? 0)) % 255] ?? 0));

/** The Reed-Solomon remainder of the data. */
function correctionOf(data: readonly number[], length: number): number[] {
  let generator = [1];
  for (let power = 0; power < length; power += 1) {
    const root = EXP[power] ?? 0;
    const next = [...generator, 0];
    generator.forEach((coefficient, index) => {
      next[index + 1] = (next[index + 1] ?? 0) ^ multiply(coefficient, root);
    });
    generator = next;
  }
  const rest = new Array<number>(length).fill(0);
  for (const byte of data) {
    const factor = byte ^ (rest.shift() ?? 0);
    rest.push(0);
    for (let index = 0; index < length; index += 1) rest[index] = (rest[index] ?? 0) ^ multiply(generator[index + 1] ?? 0, factor);
  }
  return rest;
}

const MASKS: readonly ((row: number, column: number) => boolean)[] = [
  (r, c) => (r + c) % 2 === 0,
  (r) => r % 2 === 0,
  (_, c) => c % 3 === 0,
  (r, c) => (r + c) % 3 === 0,
  (r, c) => (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0,
  (r, c) => ((r * c) % 2) + ((r * c) % 3) === 0,
  (r, c) => (((r * c) % 2) + ((r * c) % 3)) % 2 === 0,
  (r, c) => (((r + c) % 2) + ((r * c) % 3)) % 2 === 0,
];

/** The fifteen bits of the format, level L: BCH (15, 5) and the fixed mask. */
function formatBits(mask: number): number {
  const data = (0b01 << 3) | mask;
  let rest = data << 10;
  for (let bit = 14; bit >= 10; bit -= 1) if ((rest >> bit) & 1) rest ^= 0x537 << (bit - 10);
  return ((data << 10) | rest) ^ 0x5412;
}

/** How hard the symbol is to read: the four rules of the standard. */
function penalty(dark: readonly (readonly boolean[])[]): number {
  const size = dark.length;
  const at = (row: number, column: number) => dark[row]?.[column] === true;
  let total = 0;
  let count = 0;
  for (const across of [true, false])
    for (let line = 0; line < size; line += 1) {
      let run = 0;
      let bits = '';
      for (let step = 0; step < size; step += 1) {
        const value = across ? at(line, step) : at(step, line);
        const before = across ? at(line, step - 1) : at(step - 1, line);
        run = step > 0 && value === before ? run + 1 : 1;
        if (run === 5) total += 3;
        else if (run > 5) total += 1;
        bits += value ? '1' : '0';
      }
      for (let start = 0; start + 11 <= size; start += 1) {
        const part = bits.slice(start, start + 11);
        if (part === '10111010000' || part === '00001011101') total += 40;
      }
    }
  for (let row = 0; row < size; row += 1)
    for (let column = 0; column < size; column += 1) {
      const value = at(row, column);
      if (value) count += 1;
      if (row + 1 < size && column + 1 < size && value === at(row + 1, column) && value === at(row, column + 1) && value === at(row + 1, column + 1)) total += 3;
    }
  return total + 10 * Math.floor(Math.abs((count * 100) / (size * size) - 50) / 5);
}

/** The dark modules of the code, row by row; `null` when the text is too long. */
export function qrModules(text: string): readonly (readonly boolean[])[] | null {
  const bytes = [...new TextEncoder().encode(text)];
  const index = VERSIONS.findIndex(({ data }) => bytes.length <= data - 2);
  const version = VERSIONS[index];
  if (version === undefined) return null;
  const size = 21 + 4 * index;

  // Mode (4 bits), length (8 bits), the bytes, the end (4 bits), then the filling.
  const nibbles = [4, bytes.length >> 4, bytes.length & 15, ...bytes.flatMap((byte) => [byte >> 4, byte & 15]), 0];
  const data = Array.from({ length: nibbles.length / 2 }, (_, at) => ((nibbles[2 * at] ?? 0) << 4) | (nibbles[2 * at + 1] ?? 0));
  for (let filling = 0xec; data.length < version.data; filling ^= 0xec ^ 0x11) data.push(filling);
  const codewords = [...data, ...correctionOf(data, version.correction)];

  const dark = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
  const fixed = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
  const put = (row: number, column: number, value: boolean) => {
    const line = dark[row];
    const reserved = fixed[row];
    if (line === undefined || reserved === undefined || column < 0 || column >= size) return;
    line[column] = value;
    reserved[column] = true;
  };
  // The three corners, with their light border.
  for (const [top, left] of [[0, 0], [0, size - 7], [size - 7, 0]] as const)
    for (let row = -1; row <= 7; row += 1)
      for (let column = -1; column <= 7; column += 1) {
        const ring = Math.max(Math.abs(row - 3), Math.abs(column - 3));
        put(top + row, left + column, ring !== 2 && ring < 4);
      }
  if (index > 0)
    for (let row = -2; row <= 2; row += 1)
      for (let column = -2; column <= 2; column += 1) put(size - 7 + row, size - 7 + column, Math.max(Math.abs(row), Math.abs(column)) !== 1);
  for (let at = 8; at < size - 8; at += 1) {
    put(6, at, at % 2 === 0);
    put(at, 6, at % 2 === 0);
  }
  const putFormat = (mask: number) => {
    const bits = formatBits(mask);
    for (let bit = 0; bit < 15; bit += 1) {
      const value = ((bits >> bit) & 1) === 1;
      put(bit < 6 ? bit : bit < 8 ? bit + 1 : size - 15 + bit, 8, value);
      put(8, bit < 8 ? size - 1 - bit : bit === 8 ? 7 : 14 - bit, value);
    }
    put(size - 8, 8, true);
  };
  putFormat(0);

  // The codewords go up and down in pairs of columns, from the right.
  const places: [number, number][] = [];
  let up = true;
  for (let right = size - 1; right > 0; right -= 2) {
    if (right === 6) right = 5;
    for (let step = 0; step < size; step += 1)
      for (const column of [right, right - 1]) {
        const row = up ? size - 1 - step : step;
        if (fixed[row]?.[column] === false) places.push([row, column]);
      }
    up = !up;
  }
  const paint = (mask: number) => {
    const turn = MASKS[mask];
    places.forEach(([row, column], at) => {
      const bit = (((codewords[at >> 3] ?? 0) >> (7 - (at & 7))) & 1) === 1;
      const line = dark[row];
      if (line !== undefined) line[column] = bit !== (turn?.(row, column) ?? false);
    });
    putFormat(mask);
  };
  let best = 0;
  let least = Infinity;
  for (let mask = 0; mask < MASKS.length; mask += 1) {
    paint(mask);
    const cost = penalty(dark);
    if (cost < least) {
      least = cost;
      best = mask;
    }
  }
  paint(best);
  return dark;
}
