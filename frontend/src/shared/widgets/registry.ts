// SPDX-License-Identifier: GPL-3.0-or-later

import type { Permission } from '../../app/permissionCatalog';
import {
  SERIES_PATTERN,
  type DeviceClass,
  type OptionField,
  type OptionValue,
  type StationContext,
  type WidgetDefinition,
  type WidgetInstance,
  type WidgetOptions,
  type WidgetSize,
} from './types';

/** The typed registry of widget types (ADR-044 decision 3). */
export interface WidgetRegistry {
  readonly definitions: readonly WidgetDefinition<never>[];
  get(type: string): WidgetDefinition<never> | undefined;
}

export function createRegistry(definitions: readonly WidgetDefinition<never>[]): WidgetRegistry {
  const byType = new Map<string, WidgetDefinition<never>>();
  for (const definition of definitions) {
    if (byType.has(definition.type)) throw new Error(`widget type registered twice: ${definition.type}`);
    byType.set(definition.type, definition);
  }
  return { definitions, get: (type) => byType.get(type) };
}

/** Six columns: a quarter or a half of the computer grid is half of the tablet, anything else its full width. */
export function tabletWidth(w: number): number {
  return w <= 3 || w === 6 ? 3 : 6;
}

/**
 * The size of a widget on each device class, from its size on the computer: the tablet follows
 * `tabletWidth` and the phone is one column. `h` is a minimum: a row grows with its content. `phoneH` and `tabletH` are
 * the minimum rows of those classes when they differ from the computer.
 */
export function sizesFor(w: number, h: number, minW: number, minH: number, phoneH = h, tabletH = h): Record<DeviceClass, WidgetSize> {
  return {
    pc: { w, h, minW, minH },
    tablet: { w: tabletWidth(w), h: Math.min(12, Math.max(tabletH, minH)), minW: Math.min(6, Math.ceil(minW / 2)), minH },
    phone: { w: 1, h: Math.min(12, Math.max(phoneH, minH)), minW: 1, minH },
  };
}

/** A size for an instance whose type is unknown: it is never drawn, but it keeps a place. */
export const UNKNOWN_SIZE: Record<DeviceClass, WidgetSize> = sizesFor(4, 4, 2, 2);

/** What the user and the station allow. `can` is the permission check of the session. */
export interface Environment extends StationContext {
  readonly can: (permission: Permission) => boolean;
}

/**
 * Why an instance is, or is not, drawn:
 * - `ok`, `notImplemented`, `unsupported`: drawn (the last two as the standard state);
 * - `unknown`: the type is not in this version; `forbidden`: no permission; `advanced`: the Simple mode.
 * The last three keep their place and are neither drawn nor offered.
 */
export type WidgetVisibility = 'ok' | 'notImplemented' | 'unsupported' | 'unknown' | 'forbidden' | 'advanced';

export function visibilityOf(
  definition: WidgetDefinition<never> | undefined,
  environment: Environment,
  offered?: readonly string[],
): WidgetVisibility {
  if (definition === undefined) return 'unknown';
  if (offered !== undefined && !offered.includes(definition.type)) return 'unknown';
  if (definition.permission !== null && !environment.can(definition.permission)) return 'forbidden';
  if (definition.mode === 'advanced' && environment.mode === 'simple') return 'advanced';
  const availability = definition.availability(environment);
  return availability === 'available' ? 'ok' : availability;
}

export function isDrawn(visibility: WidgetVisibility): boolean {
  return visibility === 'ok' || visibility === 'notImplemented' || visibility === 'unsupported';
}

export function mayOffer(visibility: WidgetVisibility): boolean {
  return visibility === 'ok';
}

// ---- options ----

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function valueOf(field: OptionField, raw: unknown): OptionValue {
  switch (field.kind) {
    case 'choice':
      return field.choices.some((choice) => choice.value === raw) ? (raw as string) : field.default;
    case 'flag':
      return typeof raw === 'boolean' ? raw : field.default;
    case 'number':
      return typeof raw === 'number' && Number.isFinite(raw) ? Math.min(field.max, Math.max(field.min, raw)) : field.default;
    case 'series':
      return typeof raw === 'string' && SERIES_PATTERN.test(raw) ? raw : field.default;
    case 'seriesList': {
      if (!Array.isArray(raw)) return field.default;
      const names = raw.filter((name): name is string => typeof name === 'string' && SERIES_PATTERN.test(name));
      return [...new Set(names)].slice(0, field.max);
    }
  }
}

/** The options of the schema with a valid value each; any other key is dropped. */
export function normalizeOptions(definition: WidgetDefinition<never>, raw: unknown): WidgetOptions {
  const source = isRecord(raw) ? raw : {};
  const result: Record<string, OptionValue> = {};
  for (const field of definition.options) result[field.key] = valueOf(field, source[field.key]);
  return result;
}

export function defaultOptions(definition: WidgetDefinition<never>): WidgetOptions {
  return normalizeOptions(definition, {});
}

/** An instance brought to the current version of its type: migrated, or reset to the defaults when it cannot be. */
export function migrateInstance(registry: WidgetRegistry, instance: WidgetInstance): WidgetInstance {
  const definition = registry.get(instance.type);
  if (definition === undefined) return instance;
  if (instance.version === definition.version) {
    return { ...instance, options: normalizeOptions(definition, instance.options) };
  }
  const migrated = instance.version < definition.version ? (definition.migrate?.(instance.version, instance.options) ?? null) : null;
  return { ...instance, version: definition.version, options: normalizeOptions(definition, migrated ?? {}) };
}

