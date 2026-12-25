// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from 'node:crypto';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

/** Bulletins `writeBulletins` writes. */
export const BULLETINS = 120;
/** The offices, the classes and the products of the bulletins, in turn. */
const OFFICES = ['KWNO', 'KNHC', 'KMIA', 'PHFO'] as const;
const CLASSES = ['alert', 'forecast', 'observation'] as const;

/**
 * Writes synthetic EMWIN bulletins into the text database of a station that runs, as its own writer does. The text says that it is
 * synthetic: none was ever received. Office, class and size are known, so a test can count what a filter must find.
 */
export function writeBulletins(dataDir: string): void {
  const database = new DatabaseSync(join(dataDir, 'text-index.sqlite'));
  try {
    database.exec('PRAGMA busy_timeout = 5000');
    const insert = database.prepare(
      'INSERT INTO text_bulletins (id, received_at, issued_at, satellite, station, wmo_header, office, product, class, tier, name, header, size, truncated, checksum, file_id, text) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, NULL, ?)',
    );
    const first = Date.parse('2026-11-14T00:00:00Z');
    database.exec('BEGIN');
    for (let n = 1; n <= BULLETINS; n += 1) {
      const office = OFFICES[n % OFFICES.length] ?? '';
      const kind = CLASSES[n % CLASSES.length] ?? '';
      const wmo = `FXUS${String(60 + (n % 10))}`;
      const text = `SYNTHETIC TEST BULLETIN ${String(n)}\n${n % 10 === 0 ? 'HURRICANE WARNING FOR A MADE-UP COAST' : 'NO WARNING IN FORCE'}\n`;
      insert.run(n, first + n * 60_000, first + n * 60_000 - 30_000, 'GOES-19', `T${String(n % 7)}`, wmo, office, `TST${String(n % 5)}`, kind, 'A', `synthetic-${String(n)}.txt`, `${wmo} ${office}`, 100 + n, createHash('sha256').update(text).digest('hex'), text);
    }
    database.exec('COMMIT');
  } finally {
    database.close();
  }
}
