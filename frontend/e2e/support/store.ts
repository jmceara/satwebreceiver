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
  return pngOf(width, height, depth, raw);
}

/** The PNG of grayscale lines, each with its filter octet first. */
function pngOf(width: number, height: number, depth: 8 | 16, raw: Buffer): Buffer {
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

/**
 * Writes one product of the shape of a Level 2+ product stored before task 242: its record has
 * `image.channel=N/A` (the ancillary text says `Channel = N/A`), no channel. Returns the path of its file.
 */
export function writeLevelTwoProduct(dataDir: string): string {
  const directory = join(dataDir, 'products', 'goes-19', '2026', '11', '14', 'image-abi');
  mkdirSync(directory, { recursive: true });
  const name = 'OR_ABI-L2-ACHTF-M6_G19_s20263182200208.png';
  const file = join(directory, name);
  writeFileSync(file, grayscalePng(110, 70, 5, 8));
  writeFileSync(
    join(directory, `${name}.record`),
    [
      'format=swr-product-record/1',
      `product=${name}`,
      'type=image-abi',
      'status=complete',
      'image.satellite=GOES-19',
      'image.product=ACHT',
      'image.channel=N/A',
      'image.region=FD',
      'image.time_utc=2026-11-14T10:00:20.8Z',
      'image.format=png',
      '',
    ].join('\n'),
  );
  return file;
}

/**
 * Writes one product the way a GOES-19 reception stores a GOES-18 image the broadcast relays (task 243): the file
 * sits under the reception satellite (`goes-19`), its record says the image is of GOES-18. Returns its file path.
 * A synthetic stand-in: the pixels are a gradient, not a real GOES-18 image.
 */
export function writeRelayedProduct(dataDir: string): string {
  const directory = join(dataDir, 'products', 'goes-19', '2026', '11', '14', 'image-abi');
  mkdirSync(directory, { recursive: true });
  const name = 'GOES18_FD_CH13_20261114T165021Z.png';
  const file = join(directory, name);
  writeFileSync(file, grayscalePng(100, 100, 7, 8));
  writeFileSync(
    join(directory, `${name}.record`),
    [
      'format=swr-product-record/1',
      `product=${name}`,
      'type=image-abi',
      'status=complete',
      'satellite=goes-19',
      'image.satellite=GOES-18',
      'image.product=CMIP',
      'image.channel=13',
      'image.region=FD',
      'image.time_utc=2026-11-14T16:50:21.3Z',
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

/** One product of the organized store: where it is stored and what its record says. */
interface OrganizedProduct {
  readonly satellite: string;
  readonly channel: string;
  readonly region: string;
  readonly status: 'complete' | 'incomplete';
  readonly time: string;
}

/** The products of `writeOrganizedStore`: two satellites, two channels, two regions, two days, one incomplete image. */
export const ORGANIZED: readonly OrganizedProduct[] = [
  { satellite: 'goes-19', channel: 'C13', region: 'Full Disk', status: 'complete', time: '2026-11-14T12:00:00Z' },
  { satellite: 'goes-19', channel: 'C13', region: 'Full Disk', status: 'complete', time: '2026-11-14T12:10:00Z' },
  { satellite: 'goes-19', channel: 'C13', region: 'Full Disk', status: 'complete', time: '2026-11-14T12:20:00Z' },
  { satellite: 'goes-19', channel: 'C13', region: 'Full Disk', status: 'complete', time: '2026-11-14T12:30:00Z' },
  { satellite: 'goes-19', channel: 'C02', region: 'Full Disk', status: 'incomplete', time: '2026-11-14T14:00:00Z' },
  { satellite: 'goes-19', channel: 'C02', region: 'Mesoscale 1', status: 'complete', time: '2026-11-14T15:00:00Z' },
  { satellite: 'goes-18', channel: 'C13', region: 'Full Disk', status: 'complete', time: '2026-11-13T09:00:00Z' },
  { satellite: 'goes-18', channel: 'C13', region: 'Full Disk', status: 'complete', time: '2026-11-13T09:10:00Z' },
  { satellite: 'goes-18', channel: 'C02', region: 'Full Disk', status: 'complete', time: '2026-11-13T20:00:00Z' },
];

/**
 * Writes the products of `ORGANIZED` (a PNG and its record each) in the layout of the store, so that
 * every criterion of the gallery has more than one value.
 */
export function writeOrganizedStore(dataDir: string): void {
  ORGANIZED.forEach((product, n) => {
    const [year = '', month = '', day = ''] = product.time.slice(0, 10).split('-');
    const directory = join(dataDir, 'products', product.satellite, year, month, day, 'image-abi');
    mkdirSync(directory, { recursive: true });
    const name = `organized-${String(n).padStart(2, '0')}.png`;
    writeFileSync(join(directory, name), grayscalePng(96, 64, n));
    writeFileSync(
      join(directory, `${name}.record`),
      [
        'format=swr-product-record/1',
        `product=${name}`,
        'type=image-abi',
        `status=${product.status}`,
        `image.satellite=${product.satellite.toUpperCase()}`,
        `image.channel=${product.channel}`,
        `image.region=${product.region}`,
        `image.time_utc=${product.time}`,
        'image.format=png',
        '',
      ].join('\n'),
    );
  });
}

/** What `writeScanProduct` writes: one image of the store with the attributes of a scan. */
export interface ScanProduct {
  /** File name without the directory (it ends in `.png`). */
  readonly name: string;
  /** The channel as the index stores it (`2`, `13`). */
  readonly channel: string;
  /** The scan time, UTC, `2026-11-10T12:00:03Z`; the file is stored under its day. */
  readonly time: string;
  readonly width: number;
  readonly height: number;
  readonly satellite?: string;
  readonly region?: string;
  readonly status?: 'complete' | 'incomplete';
  readonly seed?: number;
  /** An image data function (`lrit.data_function`) so the pixels have physical values. */
  readonly dataFunction?: string;
}

/**
 * An image data function of the shape of the HRIT broadcast (an inverted brightness temperature scale, 255 the coldest):
 * `255` is 180 K and `0` is 330 K. Synthetic: not the function of any real channel.
 */
export function syntheticDataFunction(): string {
  const lines = ['$HALFTONE:=8', '_NAME:=toa_brightness_temperature', '_UNIT:=K'];
  for (let count = 255; count >= 0; count -= 1) {
    lines.push(`${String(count)}:=${(330 - (count * 150) / 255).toFixed(4)}`);
  }
  return lines.join('\n');
}

/** Writes one 8-bit grayscale product with the attributes of `product` and returns the path of its file. */
export function writeScanProduct(dataDir: string, product: ScanProduct): string {
  const satellite = product.satellite ?? 'goes-19';
  const [year = '', month = '', day = ''] = product.time.slice(0, 10).split('-');
  const directory = join(dataDir, 'products', satellite, year, month, day, 'image-abi');
  mkdirSync(directory, { recursive: true });
  const file = join(directory, product.name);
  writeFileSync(file, grayscalePng(product.width, product.height, product.seed ?? 1, 8));
  const lines = [
    'format=swr-product-record/1',
    `product=${product.name}`,
    'type=image-abi',
    `status=${product.status ?? 'complete'}`,
    `image.satellite=${satellite.toUpperCase()}`,
    'image.product=CMIP',
    `image.channel=${product.channel}`,
    `image.region=${product.region ?? 'FD'}`,
    `image.time_utc=${product.time}`,
    'image.format=png',
  ];
  if (product.dataFunction !== undefined) {
    // A record escapes the backslash and the line break.
    lines.push(`lrit.data_function=${product.dataFunction.replaceAll('\\', '\\\\').replaceAll('\n', '\\x0A')}`);
  }
  lines.push('');
  writeFileSync(join(directory, `${product.name}.record`), lines.join('\n'));
  return file;
}

/** The side of the parts of `writeFullDiskScan`, in pixels. */
const DISK_SIDE = 600;

/**
 * Writes the two parts of one full-disk scan, visible (02) and infrared (13), with the navigation and the calibration that the
 * colour rules need: the station itself makes the colour picture of them. Synthetic: a disk of grains, not a picture of the Earth.
 */
export function writeFullDiskScan(dataDir: string, time: string): void {
  const directory = join(dataDir, 'products', 'goes-19', ...time.slice(0, 10).split('-'), 'image-abi');
  mkdirSync(directory, { recursive: true });
  const ratio = DISK_SIDE / 5424;
  const scaling = String(Math.round(20_425_338 * ratio));
  const middle = String(DISK_SIDE / 2);
  const step = (0.000056 / ratio).toFixed(9);
  for (const channel of ['2', '13']) {
    const raw = Buffer.alloc(DISK_SIDE * (1 + DISK_SIDE));
    let grain = Date.parse(time) / 1000 + Number(channel);
    for (let y = 0; y < DISK_SIDE; y += 1)
      for (let x = 0; x < DISK_SIDE; x += 1) {
        if (Math.hypot(x - DISK_SIDE / 2, y - DISK_SIDE / 2) > DISK_SIDE / 2 - 4) continue;
        grain = (grain * 48_271) % 2_147_483_647;
        raw[y * (1 + DISK_SIDE) + 1 + x] = 40 + (grain % 60);
      }
    const name = `disk-${channel}-${time.replaceAll(/[^0-9]/g, '')}.png`;
    writeFileSync(join(directory, name), pngOf(DISK_SIDE, DISK_SIDE, 8, raw));
    const record = [
      'format=swr-product-record/1',
      `product=${name}`,
      'type=image-abi',
      'status=complete',
      'image.satellite=GOES-19',
      'image.product=CMIP',
      `image.channel=${channel}`,
      'image.region=FD',
      `image.time_utc=${time}`,
      `image.columns=${String(DISK_SIDE)}`,
      `image.lines=${String(DISK_SIDE)}`,
      'image.format=png',
      'lrit.segment.start_column=0',
      'lrit.segment.start_line=0',
      'lrit.navigation.projection=geos(-75.0)',
      `lrit.navigation.column_scaling=${scaling}`,
      `lrit.navigation.line_scaling=${scaling}`,
      `lrit.navigation.column_offset=${middle}`,
      `lrit.navigation.line_offset=${middle}`,
      'lrit.ancillary=Satellite = G19;Region = Full Disk;perspective_point_height = 35786023.000000 meter;' +
        'semi_major_axis = 6378137.000000 meter;semi_minor_axis = 6356752.314140 meter;sweep_angle_axis = x;' +
        `x_scale_factor = ${step} radian;x_add_offset = -0.151843995 radian;y_scale_factor = -${step} radian;y_add_offset = 0.151843995 radian`,
    ];
    if (channel === '13') record.push(`lrit.data_function=${syntheticDataFunction().replaceAll('\\', '\\\\').replaceAll('\n', '\\x0A')}`);
    writeFileSync(join(directory, `${name}.record`), [...record, ''].join('\n'));
  }
}
