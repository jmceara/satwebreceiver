// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { isConfigSchema } from '../../api/guards';
import type { ConfigField } from '../../api/types';
import { editorOf, fromDraft, toDraft } from './fieldModel';
import { emptyRow, estimateBitsPerSecond, parsePort, parseSeconds, rowProblem, rowsFromJson, rowsToJson } from './remoteSources';

if (!isConfigSchema(schemaSample)) throw new Error('unexpected sample');
/** The metadata the backend serves (`tests/data/api/config-schema.json`, checked by its contract test). */
const REMOTE = schemaSample.fields.find((field) => field.key === 'sdr.remoteSources') as ConfigField;

/**
 * The model of the remote sources. Their editing moved to the Receivers screen (task 328), whose tests
 * are in `modules/sdr-manager/sdrManager.test.tsx`.
 */
const STORED = [
  {
    id: 'shed',
    name: 'Shed receiver',
    protocol: 'rtltcp',
    host: 'pi.lan',
    port: 1234,
    connectTimeoutMs: 5000,
    inactivityTimeoutMs: 5000,
    reconnect: { enabled: true, initialIntervalMs: 2000, maxIntervalMs: 60000 },
    options: { 'rtltcp.biasTeeFork': false },
  },
];
describe('the remote sources model', () => {
  it('holds one row per source and saves the same list the file has', () => {
    expect(editorOf(REMOTE)).toBe('remoteSources');
    const rows = toDraft(REMOTE, STORED);
    expect(rows).toHaveLength(1);
    expect(fromDraft(REMOTE, rows)).toEqual({ ok: true, value: STORED });
    expect(toDraft(REMOTE, undefined)).toEqual([]);
    expect(fromDraft(REMOTE, [])).toEqual({ ok: true, value: [] });
  });

  it('keeps an option this version does not know, and writes only the options of the protocol', () => {
    const rows = rowsFromJson([{ ...STORED[0], options: { 'rtltcp.biasTeeFork': true, 'rtltcp.future': 3 } }]);
    const [json] = rowsToJson(rows) as { options: Record<string, unknown> }[];
    expect(json?.options).toEqual({ 'rtltcp.biasTeeFork': true, 'rtltcp.future': 3 });
    const spy = rowsToJson([{ ...(rows[0] as (typeof rows)[number]), protocol: 'spyserver', format: 'cu8' }]) as {
      options: Record<string, unknown>;
    }[];
    expect(spy[0]?.options['spyserver.format']).toBe('cu8');
    expect(spy[0]?.options['rtltcp.biasTeeFork']).toBeUndefined();
  });

  it('reads times in seconds with a comma or a point, and ports as whole numbers', () => {
    expect(parseSeconds('0.5')).toBe(500);
    expect(parseSeconds('2,5')).toBe(2500);
    expect(parseSeconds('abc')).toBeNull();
    expect(parseSeconds('')).toBeNull();
    expect(parsePort('1234')).toBe(1234);
    expect(parsePort('0')).toBeNull();
    expect(parsePort('70000')).toBeNull();
    expect(parsePort('12a')).toBeNull();
  });

  it('refuses a row that is not complete, or an identifier used twice', () => {
    const base = { ...emptyRow([]), id: 'a', name: 'A', host: 'pi.lan' };
    expect(rowProblem(base, [base], 0)).toBeNull();
    expect(rowProblem({ ...base, id: 'Bad Id' }, [base], 0)).toBe('missingSourceId');
    expect(rowProblem({ ...base, name: ' ' }, [base], 0)).toBe('missingSourceName');
    expect(rowProblem({ ...base, host: '' }, [base], 0)).toBe('missingHost');
    expect(rowProblem({ ...base, port: '0' }, [base], 0)).toBe('badPort');
    expect(rowProblem({ ...base, maxIntervalS: 'x' }, [base], 0)).toBe('badSeconds');
    expect(rowProblem(base, [base, base], 0)).toBe('duplicateSourceId');
  });

  it('estimates the bandwidth as the ADR does, per protocol, decimation and format', () => {
    // rtl_tcp: 2 bytes per sample of the whole band.
    expect(estimateBitsPerSecond('rtltcp', 2_048_000, 1, 'cs16')).toBe(32_768_000);
    expect(estimateBitsPerSecond('rtltcp', 2_400_000, 1, 'cs16')).toBe(38_400_000);
    // SpyServer: the decimated band, 2 or 4 bytes a sample.
    expect(estimateBitsPerSecond('spyserver', 6_000_000, 4, 'cs16')).toBe(48_000_000);
    expect(estimateBitsPerSecond('spyserver', 2_400_000, 2, 'cu8')).toBe(19_200_000);
  });
});
