// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Where the Simple mode is and where each mode was left (ADR-046). Small and without JSX: the frame of the full
 * interface reads it, and the screens themselves are loaded on demand.
 */

/** The home of the Simple mode (*Images*); *Antenna* and *Settings* are below it. */
export const SIMPLE_HOME = '/simple';
export const SIMPLE_ANTENNA = '/simple/antenna';
/** Pointing the antenna, and the page the phone opens at the antenna. */
export const SIMPLE_ALIGN = '/simple/antenna/align';
export const SIMPLE_PHONE = '/simple/antenna/phone';
/** Present in the address when the alignment is a step of the first run. */
export const FIRST_RUN_QUERY = 'first';
export const SIMPLE_SETTINGS = '/simple/settings';
/** The first run: the questions of a station that has no reception yet. */
export const SIMPLE_SETUP = '/simple/setup';
/** The last step of the first run: waiting for the first picture. */
export const SIMPLE_FIRST_PICTURE = '/simple/first-picture';
/** Present in its address when the antenna was left for later. */
export const LATER_QUERY = 'later';

const LAST_SIMPLE_KEY = 'swr.simpleScreens.last';
const LAST_FULL_KEY = 'swr.fullInterface.last';

function read(key: string): string | null {
  try {
    return window.sessionStorage.getItem(key);
  } catch {
    // Storage blocked: nothing is remembered.
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    window.sessionStorage.setItem(key, value);
  } catch {
    // Storage blocked: nothing is remembered.
  }
}

/** The screen of the Simple mode that is open: the mode returns to it. */
export function rememberSimplePlace(address: string): void {
  write(LAST_SIMPLE_KEY, address);
}

/** The screen of the full interface that is open, with its query: the Advanced mode returns to it. */
export function rememberFullPlace(address: string): void {
  write(LAST_FULL_KEY, address);
}

const isSimpleAddress = (address: string) => address === SIMPLE_HOME || address.startsWith(`${SIMPLE_HOME}/`);

/** Where the Simple mode was left, or its home. */
export function lastSimplePlace(): string {
  const address = read(LAST_SIMPLE_KEY);
  return address !== null && isSimpleAddress(address) ? address : SIMPLE_HOME;
}

/** Where the full interface was left, or the dashboard. An address that is not one of this application is ignored. */
export function lastFullPlace(): string {
  const address = read(LAST_FULL_KEY);
  return address !== null && /^\/(?![/\\])/.test(address) && !isSimpleAddress(address) ? address : '/';
}
