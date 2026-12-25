// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Where the new Simple mode is and when it is in use (ADR-046, task 439). Small and without JSX: the frame of the full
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

/**
 * Whether the Simple mode opens the new screens for everyone. Off until task 445, when first run, images and alignment are
 * delivered: until then the mode keeps the screens of ADR-026. The new ones open from their address, and stay in use
 * in that browser tab.
 */
const SIMPLE_SCREENS_ON: boolean = false;

const OPENED_KEY = 'swr.simpleScreens';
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

/** Whether the Simple mode of this browser tab is the new one. */
export function simpleScreensInUse(): boolean {
  return SIMPLE_SCREENS_ON || read(OPENED_KEY) === 'opened';
}

/** A screen of the new Simple mode was opened: the mode leads to it from now on, in this tab. */
export function rememberSimplePlace(address: string): void {
  write(OPENED_KEY, 'opened');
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
