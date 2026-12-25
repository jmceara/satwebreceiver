// SPDX-License-Identifier: GPL-3.0-or-later

import type { DashboardLook } from './look';
import type { ComponentType } from 'react';

import type { Permission } from '../../app/permissionCatalog';
import type { TranslationKey } from '../../i18n/catalog';
import type { DashboardPreset, DashboardStyle } from '../preferences';

/**
 * The model of the widget engine (task 408, ADR-044 decisions 2 and 3). The stored shape is the
 * `dashboards.<style>` object of `docs/frontend/schemas/ui-preferences.schema.json`.
 */

export type DeviceClass = 'pc' | 'tablet' | 'phone';

export const DEVICE_CLASSES: readonly DeviceClass[] = ['pc', 'tablet', 'phone'];

/** Columns of the grid of each device class. */
export const COLUMNS: Readonly<Record<DeviceClass, number>> = { pc: 12, tablet: 6, phone: 1 };

/** Rows of a place: the schema allows 2 to 12. */
export const MIN_ROWS = 2;
export const MAX_ROWS = 12;
export const MAX_Y = 999;
/** Limits of the schema, repeated by the validation of the server. */
export const MAX_INSTANCES = 48;
export const MAX_PAGES = 8;

/** A place of an instance in the grid of one device class; `h` counts rows. */
export interface Place {
  readonly id: string;
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}

/** What a widget needs from its place: the size of one device class. */
export interface WidgetSize {
  readonly w: number;
  readonly h: number;
  readonly minW: number;
  readonly minH: number;
}

/** A flat, bounded option value (schema `options`). */
export type OptionValue = string | number | boolean | null | readonly string[];
export type WidgetOptions = Readonly<Record<string, OptionValue>>;

/** One drawn instance of a widget type, kept once with its options. */
export interface WidgetInstance {
  readonly id: string;
  readonly type: string;
  readonly version: number;
  readonly options?: WidgetOptions;
}

export type PageRange = '15m' | '1h' | '6h' | '24h' | '7d';

export interface PageSettings {
  readonly range?: PageRange;
  readonly compare?: boolean;
  readonly syncZoom?: boolean;
}

/** The place of every instance for each device class; `null` or absent follows the `pc` grid. */
export interface PageGrids {
  readonly pc?: readonly Place[] | null;
  readonly tablet?: readonly Place[] | null;
  readonly phone?: readonly Place[] | null;
}

export interface PageLayout {
  readonly settings?: PageSettings;
  readonly widgets: readonly WidgetInstance[];
  readonly grids: PageGrids;
}

/** The layout of one style: the preset it started from and the pages the person edited. */
export interface DashboardLayout {
  readonly preset?: DashboardPreset | null;
  readonly pages: Readonly<Record<string, PageLayout>>;
}

// ---- registry ----

export type WidgetCategory = 'status' | 'charts' | 'images' | 'events' | 'signal' | 'system';
export const WIDGET_CATEGORIES: readonly WidgetCategory[] = ['status', 'charts', 'images', 'events', 'signal', 'system'];

export type WidgetAvailability = 'available' | 'notImplemented' | 'unsupported';

/** A typed field of the options panel. The value is stored under `key`. */
export type OptionField =
  | {
      readonly kind: 'choice';
      readonly key: string;
      readonly labelKey: TranslationKey;
      readonly choices: readonly { readonly value: string; readonly labelKey: TranslationKey }[];
      readonly default: string;
    }
  | { readonly kind: 'flag'; readonly key: string; readonly labelKey: TranslationKey; readonly default: boolean }
  | {
      readonly kind: 'number';
      readonly key: string;
      readonly labelKey: TranslationKey;
      readonly min: number;
      readonly max: number;
      readonly default: number;
    }
  /** A measurement name (`pipeline.mer_db`); the chooser from the series list arrives with task 409. */
  | { readonly kind: 'series'; readonly key: string; readonly labelKey: TranslationKey; readonly default: string }
  | {
      readonly kind: 'seriesList';
      readonly key: string;
      readonly labelKey: TranslationKey;
      readonly max: number;
      readonly default: readonly string[];
    };

export type OptionSchema = readonly OptionField[];

export const SERIES_PATTERN = /^[a-z][a-z0-9_.]{0,63}$/;

/** What a widget component receives. */
export interface WidgetProps<O = WidgetOptions> {
  readonly id: string;
  readonly options: O;
  readonly deviceClass: DeviceClass;
  /** True while the dashboard is in edit mode: a widget draws no live subscription work it can skip. */
  readonly editing: boolean;
}

export interface WidgetDefinition<O = WidgetOptions> {
  /** Stable, lowercase with hyphens. */
  readonly type: string;
  /** Version of the option schema. */
  readonly version: number;
  readonly titleKey: TranslationKey;
  readonly descriptionKey: TranslationKey;
  /** A title of the instance that depends on its options (the group of a table); absent or `null`: `titleKey`. */
  readonly instanceTitle?: (options: WidgetOptions, look: DashboardLook) => TranslationKey | null;
  /** The title when the key of `instanceTitle` has no translation (a measurement the interface has no name for). */
  readonly instanceName?: (options: WidgetOptions) => string;
  /**
   * `titled` (default): the box draws its title, with room beside it for what the widget adds (`headSlots.tsx`).
   * `bare`: the widget draws its own heading and the title is only for assistive technology and edit mode.
   */
  readonly frame?: 'titled' | 'bare';
  /** A small card: on a phone two of them in a row share the width. */
  readonly small?: boolean;
  readonly category: WidgetCategory;
  readonly permission: Permission | null;
  readonly sizes: Readonly<Record<DeviceClass, WidgetSize>>;
  readonly options: OptionSchema;
  /** Series, resources and channels the widget reads (documentation of the page data service of task 409). */
  readonly sources: readonly string[];
  readonly availability: () => WidgetAvailability;
  /** More than one instance per page. */
  readonly multiple: boolean;
  /** Options of an older version, or `null` when they cannot be migrated (the defaults are used). */
  readonly migrate?: (from: number, options: unknown) => WidgetOptions | null;
  readonly load: () => Promise<{ readonly default: ComponentType<WidgetProps<O>> }>;
}

/** A style of the dashboard: data only (ADR-044 decision 1). */
export interface DashboardStyleDefinition {
  readonly id: DashboardStyle;
  readonly titleKey: TranslationKey;
  /** Pages in order; a style with one page shows no page selector. */
  readonly pages: readonly { readonly id: string; readonly titleKey: TranslationKey }[];
  readonly defaultDensity: 'comfortable' | 'compact';
  /** The page chrome the style draws around the grid (task 410); absent: the toolbar only. */
  readonly chrome?: {
    /** The station name with the state of the reception, the choice of style, and the controls of the page in one row above the grid. */
    readonly story?: boolean;
    /** The health of the station above every page, and the pages, the range and the controls in one row under it (task 411). */
    readonly analytics?: boolean;
    /** The title above everything, the widgets of `top` under it, and then a bar with the range and the zoom of the page (task 412). */
    readonly mission?: boolean;
    /** The title with a sentence on the reception and the controls of the page in one row above the grid (task 414). */
    readonly chain?: boolean;
    /** Types drawn above that bar, in edit mode part of the grid as any other. */
    readonly top?: readonly string[];
    /** A range control in the toolbar that every chart and card of the page follows. */
    readonly range?: boolean;
  };
  /** Types the style offers; absent: every type. */
  readonly offers?: readonly string[];
  /** The full default layout of each preset. */
  readonly presets: Readonly<Record<DashboardPreset, Readonly<Record<string, PageLayout>>>>;
}
