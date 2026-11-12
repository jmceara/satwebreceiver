// SPDX-License-Identifier: GPL-3.0-or-later

import type { ConfigField } from '../../api/types';

/** What a form control holds: a flag, or the text of the field. */
export type Draft = string | boolean;

export type Parsed =
  | { readonly ok: true; readonly value: unknown }
  | {
      readonly ok: false;
      readonly reason: 'notInteger' | 'badOverride' | 'badSelection' | 'badFrequency' | 'badJson';
    };

/** The option name of a key: `network.port` becomes `port`. */
export function optionOf(field: ConfigField): string {
  return field.key.slice(field.key.indexOf('.') + 1);
}

/** The section of a key: `network.port` becomes `network`. */
export function sectionOf(field: ConfigField): string {
  return field.key.slice(0, field.key.indexOf('.'));
}

/** The value of an option in the document the server sent. */
export function valueAt(settings: Record<string, unknown>, field: ConfigField): unknown {
  const section = settings[sectionOf(field)];
  return typeof section === 'object' && section !== null
    ? (section as Record<string, unknown>)[optionOf(field)]
    : undefined;
}

function lines(value: unknown): string {
  return Array.isArray(value) ? value.map(String).join('\n') : '';
}

/** One `name=value` line per override, in the order the server sent. */
function overrideLines(value: unknown): string {
  if (typeof value !== 'object' || value === null) return '';
  return Object.entries(value as Record<string, unknown>)
    .map(([name, item]) => `${name}=${String(item)}`)
    .join('\n');
}

/** The text or flag a control shows for a value of the document. */
export function toDraft(field: ConfigField, value: unknown): Draft {
  switch (field.kind.type) {
    case 'boolean':
      return value === true;
    case 'networkList':
    case 'hostNameList':
      return lines(value);
    case 'profileOverrides':
    case 'satelliteSelection':
    case 'satelliteFrequencyOverrides':
      return overrideLines(value);
    case 'sdrDevices':
    case 'sdrPlaybackFiles':
    case 'pipelineInstances':
      return JSON.stringify(value ?? {}, null, 2);
    case 'integer':
    case 'path':
    case 'enumeration':
    case 'ipAddress':
      return typeof value === 'string' || typeof value === 'number' ? String(value) : '';
  }
}

function splitLines(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line !== '');
}

function parseOverrides(text: string): Parsed {
  const result: Record<string, unknown> = {};
  for (const line of splitLines(text)) {
    const at = line.indexOf('=');
    if (at <= 0) return { ok: false, reason: 'badOverride' };
    const name = line.slice(0, at).trim();
    const raw = line.slice(at + 1).trim();
    if (raw === 'true' || raw === 'false') {
      result[name] = raw === 'true';
    } else if (/^-?\d+$/.test(raw)) {
      result[name] = Number(raw);
    } else {
      return { ok: false, reason: 'badOverride' };
    }
  }
  return { ok: true, value: result };
}

/** `pipeline=profile` lines: both sides are text; whether the profile exists is the server's. */
function parseSelection(text: string): Parsed {
  const result: Record<string, string> = {};
  for (const line of splitLines(text)) {
    const at = line.indexOf('=');
    const name = line.slice(0, at).trim();
    const raw = line.slice(at + 1).trim();
    if (at <= 0 || raw === '') return { ok: false, reason: 'badSelection' };
    result[name] = raw;
  }
  return { ok: true, value: result };
}

/** A JSON object (device entries); its keys and options are checked by the server. */
function parseObject(text: string): Parsed {
  const trimmed = text.trim();
  if (trimmed === '') return { ok: true, value: {} };
  try {
    const value: unknown = JSON.parse(trimmed);
    return typeof value === 'object' && value !== null && !Array.isArray(value)
      ? { ok: true, value }
      : { ok: false, reason: 'badJson' };
  } catch {
    return { ok: false, reason: 'badJson' };
  }
}

/** `profile/transmission=hertz` lines. */
function parseFrequencies(text: string): Parsed {
  const result: Record<string, number> = {};
  for (const line of splitLines(text)) {
    const at = line.indexOf('=');
    const name = line.slice(0, at).trim();
    const raw = line.slice(at + 1).trim();
    if (at <= 0 || !/^-?\d+$/.test(raw)) return { ok: false, reason: 'badFrequency' };
    result[name] = Number(raw);
  }
  return { ok: true, value: result };
}

/**
 * The value a control's draft stands for. Only the shape is checked here (a whole number, a
 * `name=value` line); every rule about limits and formats is the server's, which answers with the
 * problems by field.
 */
export function fromDraft(field: ConfigField, draft: Draft): Parsed {
  if (typeof draft === 'boolean') return { ok: true, value: draft };
  switch (field.kind.type) {
    case 'integer': {
      const text = draft.trim();
      return /^-?\d+$/.test(text) ? { ok: true, value: Number(text) } : { ok: false, reason: 'notInteger' };
    }
    case 'networkList':
    case 'hostNameList':
      return { ok: true, value: splitLines(draft) };
    case 'profileOverrides':
      return parseOverrides(draft);
    case 'satelliteSelection':
      return parseSelection(draft);
    case 'satelliteFrequencyOverrides':
      return parseFrequencies(draft);
    case 'sdrDevices':
    case 'sdrPlaybackFiles':
    case 'pipelineInstances':
      return parseObject(draft);
    case 'boolean':
    case 'path':
    case 'enumeration':
    case 'ipAddress':
      return { ok: true, value: draft.trim() };
  }
}

/** Whether two values of the document are the same (documents are plain JSON). */
export function sameValue(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
