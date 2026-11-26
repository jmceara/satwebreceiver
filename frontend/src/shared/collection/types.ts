// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import type { StandardStateName } from '../../api/types';
import type { SaveItem } from '../../modules/configuration/itemSave';
import type { InterfaceMode } from '../interfaceMode';

/**
 * The screen description of a collection screen (ADR-038, docs/frontend/layout-styles.md#screen-description):
 * written once per screen and read by every layout style. Texts are already translated.
 */
export interface ScreenDescription {
  /** The module the screen belongs to; its path is the base of the item routes. */
  readonly module: string;
  readonly title: string;
  /** One sentence that says what the screen is for. */
  readonly purpose: string;
  /** The noun of one item and of several (`receiver`, `receivers`), lower case. */
  readonly noun: { readonly one: string; readonly many: string };
  /** Opens the *add* dialog of ADR-035. */
  readonly add?: { readonly label: string; readonly onAdd: () => void } | undefined;
  /** Up to three summary columns: table columns in *table-panel*, the second line elsewhere. */
  readonly summaryColumns?: readonly SummaryColumn[] | undefined;
  readonly items: readonly CollectionItem[];
  /** What the screen says when it has no item. */
  readonly empty: { readonly title: string; readonly text: string };
  /**
   * Screen-wide controls and their outcome, drawn under the page title in every style and with no
   * item too (the *Refresh* search of Receivers, its result and the time of the last search).
   */
  readonly toolbar?: ReactNode | undefined;
}

export interface SummaryColumn {
  readonly id: string;
  readonly label: string;
}

/** A standard state; `Warning` and `Error` carry their translated reason. */
export interface ItemState {
  readonly name: StandardStateName;
  readonly reason?: string | undefined;
}

export interface CollectionItem {
  /** Stable id, used in the route (`/<module>/<item>/<section>`). */
  readonly id: string;
  readonly name: string;
  /** One line. */
  readonly description: string;
  readonly state: ItemState;
  /** A short tag such as *Active* or *Autostart*. */
  readonly tag?: string | undefined;
  /** Values of the summary columns, by column id. */
  readonly summary?: Readonly<Record<string, string>> | undefined;
  /** At most one is primary. */
  readonly actions?: readonly ItemAction[] | undefined;
  readonly alert?: ItemAlertDescription | undefined;
  /** The first is *Overview*. */
  readonly sections: readonly ItemSection[];
  /**
   * Shown in place of the sections while the item's detail is read from the server (a loading
   * indicator, or an error block with its retry).
   */
  readonly pending?: ReactNode | undefined;
}

export interface ItemAction {
  readonly id: string;
  readonly label: string;
  readonly onAct: () => void;
  readonly primary?: boolean | undefined;
  readonly danger?: boolean | undefined;
  readonly disabled?: boolean | undefined;
  /**
   * The action the *table-panel* style also draws on the row of the table (*Start* for a pipeline
   * instance); the first marked one of an item. Every style still draws it in the item's header.
   */
  readonly quick?: boolean | undefined;
}

export type AlertTone = 'info' | 'success' | 'attention' | 'error';

export interface ItemAlertDescription {
  readonly tone: AlertTone;
  readonly title: string;
  readonly text: string;
  /** Another item's address (`/sdr-manager/rtl-0`), with the text of the link. */
  readonly link?: { readonly label: string; readonly to: string } | undefined;
}

/** A section of an item: an id (used in the route), a label, and its content as one or more blocks. */
export interface ItemSection {
  readonly id: string;
  readonly label: string;
  readonly blocks: readonly SectionBlock[];
}

export type SectionBlock = FactsBlock | SettingsBlock | StagesBlock | ChipsBlock | EventsBlock | TextBlock | LiveBlock;

/** The kinds a section is drawn with (docs/frontend/layout-styles.md#detail-body). */
export type BlockKind = SectionBlock['kind'];

export interface TextBlock {
  readonly kind: 'text';
  readonly text: string;
}

/**
 * Controls that act on a running thing at once, with no save bar (the live tuning of an open
 * receiver): the screen draws them, the body gives them their place. Never stored settings.
 */
export interface LiveBlock {
  readonly kind: 'live';
  readonly heading?: string | undefined;
  readonly content: ReactNode;
  /** What *levels* says of the block in the row of its section (*Tuning, gain and Bias-T*). */
  readonly summary?: string | undefined;
}

export interface FactRow {
  readonly id: string;
  readonly label: string;
  readonly value: ReactNode;
  /** An operational value: drawn in the mono font. */
  readonly mono?: boolean | undefined;
  /** Unit after the value (`MHz`). */
  readonly unit?: string | undefined;
  /** Source and date of a verified value, or any short note. */
  readonly note?: string | undefined;
}

export interface FactsBlock {
  readonly kind: 'facts';
  readonly heading?: string | undefined;
  readonly rows: readonly FactRow[];
  /** Steps of a flow (*Receiver → Demodulation → Decoding → Products*), drawn above the rows. */
  readonly flow?: readonly string[] | undefined;
}

export interface StageRow {
  readonly id: string;
  readonly name: string;
  readonly kind: string;
  /** The state of the stage, or the data types it takes and gives when it has none. */
  readonly state?: ItemState | undefined;
  readonly types?: string | undefined;
}

export interface StagesBlock {
  readonly kind: 'stages';
  readonly heading?: string | undefined;
  /** Numbered in this order from 1. */
  readonly stages: readonly StageRow[];
  readonly empty?: string | undefined;
}

export interface Chip {
  readonly label: string;
  /** An unsupported capability: drawn dashed. */
  readonly unsupported?: boolean | undefined;
}

export interface ChipGroup {
  readonly id: string;
  readonly label: string;
  readonly chips: readonly Chip[];
  /** The text shown when the group has no chip. */
  readonly empty?: string | undefined;
}

export interface ChipsBlock {
  readonly kind: 'chips';
  readonly heading?: string | undefined;
  readonly groups: readonly ChipGroup[];
}

export interface ItemEvent {
  readonly id: string;
  /** ISO 8601 time. */
  readonly time: string;
  readonly state: ItemState;
  readonly text: string;
}

export interface EventsBlock {
  readonly kind: 'events';
  readonly heading?: string | undefined;
  /** Drawn newest first, whatever the order here. */
  readonly events: readonly ItemEvent[];
  readonly empty?: string | undefined;
}

/** A value of a field; a set chosen with checkboxes (`choices`) is a list of values, empty for *All*. */
export type SettingValue = boolean | number | string | readonly string[];

/** One value of a `choices` field, with an optional line of help (*120 files stored*). */
export interface SetChoice {
  readonly value: string;
  readonly label: string;
  readonly hint?: string | undefined;
}

export type SettingControl =
  | { readonly type: 'switch' }
  /**
   * A set chosen with checkboxes, with *All* first: nothing chosen means all (task 339, the lists of
   * task 257). The groups may have a title (*Images*, *Other files*).
   */
  | {
      readonly type: 'choices';
      readonly groups: readonly { readonly title?: string | undefined; readonly choices: readonly SetChoice[] }[];
      readonly allLabel: string;
      /** Shown when there is nothing to choose from. */
      readonly emptyText?: string | undefined;
    }
  /** A choice with one value (the driver fixes it) is drawn as a fact. */
  | { readonly type: 'choice'; readonly choices: readonly { readonly value: string; readonly label: string }[] }
  | {
      readonly type: 'number';
      readonly unit?: string | undefined;
      readonly min?: number | undefined;
      readonly max?: number | undefined;
      readonly step?: number | undefined;
    }
  /** One line, or with `lines` a box of that many lines (the steps of a rule as JSON, task 340). */
  | { readonly type: 'text'; readonly maxLength?: number | undefined; readonly lines?: number | undefined };

export interface SettingField {
  /** Option key for the mode registry and the Advanced mode (`plugins.goesHritStoreLritFiles`). */
  readonly key: string;
  /** Name of the option in the change sent to the save (`goesHritStoreLritFiles`). */
  readonly option: string;
  readonly label: string;
  /** One sentence. */
  readonly help?: string | undefined;
  readonly control: SettingControl;
  /** The value as stored. */
  readonly value: SettingValue;
  /** Overrides the registry (`fieldMode(key)`), for fields the registry does not list. */
  readonly mode?: InterfaceMode | undefined;
  /**
   * A check made before the save (a value outside what the receiver accepts): the problem in one
   * sentence, or `undefined`. The save waits while a check fails; the server still judges the rest.
   */
  readonly check?: ((value: SettingValue) => string | undefined) | undefined;
  /**
   * The field is drawn only while another field of the block (by option name) holds one of these
   * values (the stages of a gain in the *stages* mode). A field hidden so is not counted as one
   * the Advanced mode shows, and its value is still sent when it changed.
   */
  readonly shownWhen?: SettingCondition | undefined;
}

/**
 * When a field is drawn: another field (by option name) holds one of these values, or a test of the
 * values the block holds now, for a field that depends on more than one (task 339: the limit of a
 * retention policy depends on its action and its criterion).
 */
export type SettingCondition =
  | { readonly option: string; readonly values: readonly SettingValue[] }
  | ((valueOf: (option: string) => SettingValue | undefined) => boolean);

export interface SettingsGroup {
  readonly id: string;
  readonly label: string;
  readonly fields: readonly SettingField[];
}

export interface SettingsBlock {
  readonly kind: 'settings';
  readonly groups: readonly SettingsGroup[];
  /** Saves this item alone (ADR-035 decision 3), with the changes by option name. */
  readonly save: SaveItem;
}

/**
 * How a Settings section is navigated: groups that open and close (*list-detail*, *table-panel*),
 * a group list beside one group (*item-page*), or, in *levels*, one row per group (`rows`, level 2)
 * and one group chosen by the shell (`single`, level 3).
 */
export type GroupNavigation =
  | { readonly type: 'disclosure' }
  | { readonly type: 'list' }
  | {
      readonly type: 'single';
      readonly group: string;
      /** Level of the group title; 3 when it sits under a section heading (the default), 2 when it is the heading. */
      readonly headingLevel?: 2 | 3 | undefined;
    }
  | { readonly type: 'rows'; readonly onOpen: (group: string) => void };
