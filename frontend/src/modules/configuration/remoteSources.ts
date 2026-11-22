// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The model of the remote SDR sources editor (task 283, ADR-034): the rows the controls hold, their
 * conversion to and from the `sdr.remoteSources` list of the document, the checks of shape the editor
 * makes (every rule about limits and formats is the server's) and the bandwidth estimate.
 */

/** The protocols the station can speak to a remote receiver. */
export const REMOTE_PROTOCOLS = ['rtltcp', 'spyserver'] as const;

export type RemoteProtocol = (typeof REMOTE_PROTOCOLS)[number];

/** The port each protocol's server listens on by default. */
export const DEFAULT_PORTS: Readonly<Record<RemoteProtocol, number>> = { rtltcp: 1234, spyserver: 5555 };

/** The sample formats a SpyServer can be asked for (`spyserver.format`). */
export const SPYSERVER_FORMATS = ['cs16', 'cu8'] as const;

/** The most sources the configuration holds. */
export const MAX_SOURCES = 16;

/** The default and the limits of the times, in seconds (ADR-034 decision 1). */
export const DEFAULT_CONNECT_TIMEOUT_S = '5';
export const DEFAULT_INACTIVITY_TIMEOUT_S = '5';
export const DEFAULT_INITIAL_INTERVAL_S = '2';
export const DEFAULT_MAX_INTERVAL_S = '60';

/** One remote source as the controls hold it: numbers as the text typed, times in seconds. */
export interface RemoteSourceRow {
  readonly id: string;
  readonly name: string;
  /** `rtltcp`, `spyserver`, or a value the file has that this version does not know (kept as it is). */
  readonly protocol: string;
  readonly host: string;
  readonly port: string;
  readonly connectTimeoutS: string;
  readonly inactivityTimeoutS: string;
  readonly reconnectEnabled: boolean;
  readonly initialIntervalS: string;
  readonly maxIntervalS: string;
  /** `rtltcp.biasTeeFork`. */
  readonly biasTeeFork: boolean;
  /** `spyserver.format`. */
  readonly format: string;
  /** The options of the entry this editor does not know, kept as they are. */
  readonly extraOptions: Readonly<Record<string, unknown>>;
  /** Whether the source was added in this session (its identifier is still free to choose). */
  readonly fresh: boolean;
}

/** Why a row cannot be read. */
export type RemoteRowReason = 'missingSourceId' | 'duplicateSourceId' | 'missingSourceName' | 'missingHost' | 'badPort' | 'badSeconds';

const SLUG = /^[a-z0-9][a-z0-9-]{0,31}$/;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** A time in milliseconds as seconds, without trailing zeros (`2500` is `2.5`). */
function seconds(milliseconds: unknown, fallback: string): string {
  return typeof milliseconds === 'number' && Number.isFinite(milliseconds) ? String(milliseconds / 1000) : fallback;
}

/** The milliseconds a typed number of seconds stands for; `null` when it is not a number. */
export function parseSeconds(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (!/^\d+(\.\d+)?$/.test(trimmed)) return null;
  const value = Math.round(Number(trimmed) * 1000);
  return Number.isSafeInteger(value) ? value : null;
}

/** A whole number from 1 to 65535 typed as text; `null` otherwise. */
export function parsePort(text: string): number | null {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return value >= 1 && value <= 65535 ? value : null;
}

/** A new source of the protocol, with the defaults of ADR-034 and an identifier no row has. */
export function emptyRow(rows: readonly RemoteSourceRow[], protocol: RemoteProtocol = 'rtltcp'): RemoteSourceRow {
  let number = rows.length + 1;
  while (rows.some((row) => row.id === `source-${String(number)}`)) number += 1;
  return {
    id: `source-${String(number)}`,
    name: '',
    protocol,
    host: '',
    port: String(DEFAULT_PORTS[protocol]),
    connectTimeoutS: DEFAULT_CONNECT_TIMEOUT_S,
    inactivityTimeoutS: DEFAULT_INACTIVITY_TIMEOUT_S,
    reconnectEnabled: true,
    initialIntervalS: DEFAULT_INITIAL_INTERVAL_S,
    maxIntervalS: DEFAULT_MAX_INTERVAL_S,
    biasTeeFork: false,
    format: 'cs16',
    extraOptions: {},
    fresh: true,
  };
}

/** The rows of the `sdr.remoteSources` list of the document; an entry that is not an object is ignored. */
export function rowsFromJson(value: unknown): readonly RemoteSourceRow[] {
  if (!Array.isArray(value)) return [];
  return value.filter(isRecord).map((entry) => {
    const reconnect = isRecord(entry['reconnect']) ? entry['reconnect'] : {};
    const options = isRecord(entry['options']) ? entry['options'] : {};
    const { 'rtltcp.biasTeeFork': biasTeeFork, 'spyserver.format': format, ...extra } = options;
    return {
      id: typeof entry['id'] === 'string' ? entry['id'] : '',
      name: typeof entry['name'] === 'string' ? entry['name'] : '',
      protocol: typeof entry['protocol'] === 'string' ? entry['protocol'] : 'rtltcp',
      host: typeof entry['host'] === 'string' ? entry['host'] : '',
      port: typeof entry['port'] === 'number' ? String(entry['port']) : '',
      connectTimeoutS: seconds(entry['connectTimeoutMs'], DEFAULT_CONNECT_TIMEOUT_S),
      inactivityTimeoutS: seconds(entry['inactivityTimeoutMs'], DEFAULT_INACTIVITY_TIMEOUT_S),
      reconnectEnabled: reconnect['enabled'] !== false,
      initialIntervalS: seconds(reconnect['initialIntervalMs'], DEFAULT_INITIAL_INTERVAL_S),
      maxIntervalS: seconds(reconnect['maxIntervalMs'], DEFAULT_MAX_INTERVAL_S),
      biasTeeFork: biasTeeFork === true,
      format: typeof format === 'string' ? format : 'cs16',
      extraOptions: extra,
      fresh: false,
    };
  });
}

/** The first reason a row cannot be read, or `null`. Limits and formats are the server's to judge. */
export function rowProblem(row: RemoteSourceRow, rows: readonly RemoteSourceRow[], index: number): RemoteRowReason | null {
  const id = row.id.trim();
  if (id === '' || !SLUG.test(id)) return 'missingSourceId';
  if (rows.some((other, at) => at !== index && other.id.trim() === id)) return 'duplicateSourceId';
  if (row.name.trim() === '') return 'missingSourceName';
  if (row.host.trim() === '') return 'missingHost';
  if (parsePort(row.port) === null) return 'badPort';
  const times = [row.connectTimeoutS, row.inactivityTimeoutS, row.initialIntervalS, row.maxIntervalS];
  if (times.some((text) => parseSeconds(text) === null)) return 'badSeconds';
  return null;
}

/** The options of a row: only the ones its protocol declares, and the ones this editor does not know. */
function optionsOf(row: RemoteSourceRow): Record<string, unknown> {
  const options: Record<string, unknown> = { ...row.extraOptions };
  if (row.protocol === 'rtltcp') options['rtltcp.biasTeeFork'] = row.biasTeeFork;
  if (row.protocol === 'spyserver') options['spyserver.format'] = row.format;
  return options;
}

/** The `sdr.remoteSources` list of the rows, which must have passed `rowProblem`. */
export function rowsToJson(rows: readonly RemoteSourceRow[]): readonly Record<string, unknown>[] {
  return rows.map((row) => ({
    id: row.id.trim(),
    name: row.name.trim(),
    protocol: row.protocol,
    host: row.host.trim(),
    port: parsePort(row.port),
    connectTimeoutMs: parseSeconds(row.connectTimeoutS),
    inactivityTimeoutMs: parseSeconds(row.inactivityTimeoutS),
    reconnect: {
      enabled: row.reconnectEnabled,
      initialIntervalMs: parseSeconds(row.initialIntervalS),
      maxIntervalMs: parseSeconds(row.maxIntervalS),
    },
    options: optionsOf(row),
  }));
}

/** The fields of a row that decide where the connection goes: a changed one makes a test of the saved source wrong. */
function connectionOf(row: RemoteSourceRow): string {
  return JSON.stringify([
    row.id.trim(),
    row.protocol,
    row.host.trim(),
    parsePort(row.port),
    parseSeconds(row.connectTimeoutS),
    optionsOf(row),
  ]);
}

/** Whether the saved source of this identifier has the connection the row describes (the test opens the saved one). */
export function sameConnectionAsSaved(row: RemoteSourceRow, saved: readonly RemoteSourceRow[]): boolean {
  const stored = saved.find((candidate) => candidate.id === row.id.trim());
  return stored !== undefined && connectionOf(stored) === connectionOf(row);
}

/** The sample rates the estimate offers, in samples per second. */
export const ESTIMATE_RATES: readonly number[] = [250_000, 1_024_000, 2_048_000, 2_400_000, 3_200_000];

/** The decimations of a SpyServer the estimate offers. */
export const ESTIMATE_DECIMATIONS: readonly number[] = [1, 2, 4, 8, 16];

/**
 * An estimate of the data a source sends, in bits per second (ADR-034 decision 8): rtl_tcp sends the whole band as
 * 8-bit I/Q, 2 bytes per sample; a SpyServer sends the decimated band, 2 bytes per sample as `cu8` or 4 as `cs16`.
 * Headers add under 1 %. It is an estimate from the rate asked, never a measurement.
 */
export function estimateBitsPerSecond(protocol: string, sampleRateSps: number, decimation: number, format: string): number {
  if (protocol === 'spyserver') {
    return ((sampleRateSps / Math.max(1, decimation)) * (format === 'cu8' ? 2 : 4)) * 8;
  }
  return sampleRateSps * 2 * 8;
}
