// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A reader of QR codes for the tests (byte mode, level L, versions 1 to 5), written apart from the writer: it finds the function
 * patterns by the tables of the standard and checks the Reed-Solomon syndromes.
 */

/** Data and total codewords at level L. */
const SIZES: Readonly<Record<number, readonly [number, number]>> = { 21: [19, 26], 25: [34, 44], 29: [55, 70], 33: [80, 100], 37: [108, 134] };
/** The format sequences of level L, masks 0 to 7 (ISO/IEC 18004, annex C). */
const FORMATS = ['111011111000100', '111001011110011', '111110110101010', '111100010011101', '110011000101111', '110001100011000', '110110001000001', '110100101110110'];

function isFunction(row: number, column: number, size: number): boolean {
  if (row === 6 || column === 6) return true;
  if ((row < 9 && (column < 9 || column >= size - 8)) || (row >= size - 8 && column < 9)) return true;
  return size > 21 && Math.abs(row - (size - 7)) <= 2 && Math.abs(column - (size - 7)) <= 2;
}

function times(a: number, b: number): number {
  let product = 0;
  for (let bit = 7; bit >= 0; bit -= 1) {
    product = (product << 1) ^ (product & 0x80 ? 0x11d : 0);
    if ((b >> bit) & 1) product ^= a;
  }
  return product;
}

export function readQr(code: readonly (readonly boolean[])[]): { readonly text: string; readonly damaged: boolean } {
  const size = code.length;
  const sizes = SIZES[size];
  if (sizes === undefined) throw new Error('size');
  const bit = (row: number, column: number) => (code[row]?.[column] === true ? 1 : 0);
  const around = [...[0, 1, 2, 3, 4, 5, 7, 8].map((column) => bit(8, column)), ...[7, 5, 4, 3, 2, 1, 0].map((row) => bit(row, 8))].join('');
  const mask = FORMATS.indexOf(around);
  if (mask < 0) throw new Error(`format ${around}`);
  const flipped = (r: number, c: number) => {
    const both = r * c;
    return [(r + c) % 2, r % 2, c % 3, (r + c) % 3, ((r >> 1) + Math.floor(c / 3)) % 2, (both % 2) + (both % 3), ((both % 2) + (both % 3)) % 2, (((r + c) % 2) + (both % 3)) % 2][mask] === 0;
  };
  const columns: number[] = [];
  for (let column = size - 1; column >= 0; column -= 1) if (column !== 6) columns.push(column);
  let bits = '';
  for (let pair = 0; pair < columns.length; pair += 2)
    for (let step = 0; step < size; step += 1) {
      const row = pair % 4 === 0 ? size - 1 - step : step;
      for (const column of columns.slice(pair, pair + 2)) if (!isFunction(row, column, size)) bits += String(bit(row, column) ^ (flipped(row, column) ? 1 : 0));
    }
  const words = Array.from({ length: sizes[1] }, (_, at) => parseInt(bits.slice(8 * at, 8 * at + 8), 2));
  let damaged = false;
  for (let power = 0, root = 1; power < sizes[1] - sizes[0]; power += 1, root = times(root, 2)) if (words.reduce((sum, word) => times(sum, root) ^ word, 0) !== 0) damaged = true;
  if (bits.slice(0, 4) !== '0100') throw new Error('mode');
  const length = parseInt(bits.slice(4, 12), 2);
  const bytes = Array.from({ length }, (_, at) => parseInt(bits.slice(12 + 8 * at, 20 + 8 * at), 2));
  return { text: new TextDecoder().decode(new Uint8Array(bytes)), damaged };
}
