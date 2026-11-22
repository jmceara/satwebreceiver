// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Saving one item of a section from its dialog (ADR-035): the section is sent as the server stores
 * it with only the options the dialog changed, so no other unsaved edit of the page goes with it.
 */

/** What a save from a dialog came to. */
export interface ItemSaveResult {
  readonly ok: boolean;
  /** The operator declined the confirmation of a change that affects the reception: nothing was sent. */
  readonly cancelled: boolean;
  /** The problems of the server inside an option the dialog edits, by option key and path inside it (`<id>.settings.gain`). */
  readonly details: Readonly<Record<string, Readonly<Record<string, string>>>>;
  /** A problem that belongs to no control of the dialog, already translated. */
  readonly message: string | null;
}

/** Saves the section with these options (by option name, `devices`) replaced; the rest as stored. */
export type SaveItem = (changes: Readonly<Record<string, unknown>>) => Promise<ItemSaveResult>;

export const SAVED: ItemSaveResult = { ok: true, cancelled: false, details: {}, message: null };
export const CANCELLED: ItemSaveResult = { ok: false, cancelled: true, details: {}, message: null };

/** A refusal with only a message. */
export function refused(message: string): ItemSaveResult {
  return { ok: false, cancelled: false, details: {}, message };
}
