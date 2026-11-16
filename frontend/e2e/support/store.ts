// SPDX-License-Identifier: GPL-3.0-or-later

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';

/** A grayscale PNG of `width` x `height` pixels (16 or 8 bits) with a diagonal gradient. */
export function grayscalePng(width: number, height: number, seed: number, depth: 8 | 16 = 16): Buffer {
  const bytes = depth / 8;
  const raw = Buffer.alloc(height * (1 + width * bytes));
  for (let y = 0; y < height; y += 1) {
    const row = y * (1 + width * bytes);
    raw[row] = 0;
    for (let x = 0; x < width; x += 1) {
      if (depth === 16) raw.writeUInt16BE((x * 700 + y * 500 + seed * 3000) % 65_536, row + 1 + x * 2);
      else raw[row + 1 + x] = (x * 3 + y * 2 + seed * 40) % 256;
    }
  }
  const chunk = (type: string, data: Buffer): Buffer => {
    const body = Buffer.concat([Buffer.from(type, 'latin1'), data]);
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const checksum = Buffer.alloc(4);
    checksum.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, checksum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = depth;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

/** Number of images the fixture store holds. */
export const IMAGES = 30;

/** Writes the products the store would have written (a PNG and its record) in the layout of the store. */
export function writeFixtureStore(dataDir: string): void {
  const directory = join(dataDir, 'products', 'goes-19', '2026', '11', '14', 'image-abi');
  mkdirSync(directory, { recursive: true });
  for (let n = 0; n < IMAGES; n += 1) {
    const name = `fixture-${String(n).padStart(2, '0')}.png`;
    writeFileSync(join(directory, name), grayscalePng(96, 64, n));
    const minute = String(n).padStart(2, '0');
    writeFileSync(
      join(directory, `${name}.record`),
      [
        'format=swr-product-record/1',
        `product=${name}`,
        'type=image-abi',
        n % 7 === 0 ? 'status=incomplete' : 'status=complete',
        'image.satellite=GOES-19',
        'image.channel=C13',
        'image.region=Full Disk',
        `image.time_utc=2026-11-14T12:${minute}:00Z`,
        'image.format=png',
        '',
      ].join('\n'),
    );
  }
}

/**
 * Writes one 8-bit product (older than the others, so it does not change the first page) and returns
 * the path of its file: a browser shows it as stored, so the viewer is given the original.
 */
export function writeEightBitProduct(dataDir: string): string {
  const directory = join(dataDir, 'products', 'goes-19', '2026', '11', '14', 'image-abi');
  mkdirSync(directory, { recursive: true });
  const name = 'eight-bit.png';
  const file = join(directory, name);
  writeFileSync(file, grayscalePng(120, 80, 3, 8));
  writeFileSync(
    join(directory, `${name}.record`),
    [
      'format=swr-product-record/1',
      `product=${name}`,
      'type=image-abi',
      'status=complete',
      'image.satellite=GOES-19',
      'image.channel=C02',
      'image.region=Full Disk',
      'image.time_utc=2026-11-14T11:00:00Z',
      'image.format=png',
      '',
    ].join('\n'),
  );
  return file;
}

/** The width and height of the large product: larger than the preview, so deep zoom has tiles. */
export const LARGE = { width: 3000, height: 2000 } as const;

/**
 * Writes one 8-bit product larger than the preview (it has a tile pyramid), older than every other
 * fixture so it is the last of the listing, and returns the path of its file.
 */
export function writeLargeProduct(dataDir: string): string {
  const directory = join(dataDir, 'products', 'goes-19', '2026', '11', '14', 'image-abi');
  mkdirSync(directory, { recursive: true });
  const name = 'large.png';
  const file = join(directory, name);
  writeFileSync(file, grayscalePng(LARGE.width, LARGE.height, 5, 8));
  writeFileSync(
    join(directory, `${name}.record`),
    [
      'format=swr-product-record/1',
      `product=${name}`,
      'type=image-abi',
      'status=complete',
      'image.satellite=GOES-19',
      'image.channel=C07',
      'image.region=Full Disk',
      'image.time_utc=2026-11-14T10:00:00Z',
      'image.format=png',
      '',
    ].join('\n'),
  );
  return file;
}
