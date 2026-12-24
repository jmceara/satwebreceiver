// SPDX-License-Identifier: GPL-3.0-or-later

import { isApiClientError } from '../../api/errors';
import { conflictOf, STALE_REVISION_CODE, type UiPreferencesClient } from '../../api/uiPreferences';
import { readCopy, startingCopy, writeCopy, writeLegacyTheme, type BrowserCopy } from './browserCopy';
import {
  SCHEMA_VERSION,
  effectiveOf,
  sanitize,
  sanitizeDefaults,
  type EffectivePreferences,
  type PreferencesPatch,
  type StationDefaults,
  type UiPreferences,
} from './model';

/** Wait after the last change before it is sent (ADR-044, decision 4); a layout is sent at once with `flush`. */
export const SEND_DELAY_MS = 2000;
/** Wait before a send that failed for lack of a connection is tried again. */
export const RETRY_DELAY_MS = 30_000;

/**
 * - `local`: nobody is signed in, or the station does not keep per-user preferences: the choices stay in this browser.
 * - `synced`: everything is on the server.
 * - `pending`: a change waits for its turn to be sent.
 * - `offline`: the last send did not arrive; it is tried again.
 * - `rejected`: the server refused the document; the choices stay in this browser.
 * - `conflict`: two devices changed the same key; the person chooses (second `409`).
 */
export type PreferencesStatus = 'local' | 'synced' | 'pending' | 'offline' | 'rejected' | 'conflict';

export interface PreferencesConflict {
  /** The document on the server. */
  readonly theirs: UiPreferences;
  readonly revision: number;
}

/** What the interface reads; a new object only when something changed. */
export interface PreferencesState {
  /** The signed-in user; `null` when nobody is (or authentication is off). */
  readonly user: string | null;
  readonly document: UiPreferences | null;
  readonly defaults: StationDefaults | null;
  readonly effective: EffectivePreferences;
  readonly status: PreferencesStatus;
  readonly conflict: PreferencesConflict | null;
  /** True once the answer of the server was read (or failed) after the last sign-in change. */
  readonly loaded: boolean;
}

interface ServiceOptions {
  readonly client: UiPreferencesClient;
  readonly sendDelayMs?: number;
  readonly retryDelayMs?: number;
}

const EMPTY: UiPreferences = { schemaVersion: SCHEMA_VERSION };

/** The keys a patch changes, as they are named in `pending`. */
function keysOf(patch: PreferencesPatch): string[] {
  const keys: string[] = [];
  for (const key of ['dashboardStyle', 'theme', 'density', 'menuVariant', 'menu'] as const) {
    if (key in patch) keys.push(key);
  }
  for (const style of Object.keys(patch.dashboards ?? {})) keys.push(`dashboards.${style}`);
  return keys;
}

/** `base` with the pending keys of `local` laid over it: the later save wins for the same key and nothing else is lost. */
export function applyPending(base: UiPreferences | null, local: UiPreferences | null, pending: readonly string[]): UiPreferences {
  const result: Record<string, unknown> = { ...(base ?? EMPTY), schemaVersion: SCHEMA_VERSION };
  const dashboards: Record<string, unknown> = { ...(base?.dashboards ?? {}) };
  let touchedDashboards = false;
  for (const key of pending) {
    if (key.startsWith('dashboards.')) {
      const style = key.slice('dashboards.'.length);
      const mine = local?.dashboards?.[style];
      if (mine === undefined) Reflect.deleteProperty(dashboards, style);
      else dashboards[style] = mine;
      touchedDashboards = true;
    } else {
      const value = (local as unknown as Record<string, unknown> | null)?.[key];
      if (value === undefined) Reflect.deleteProperty(result, key);
      else result[key] = value;
    }
  }
  if (touchedDashboards) result['dashboards'] = dashboards;
  return result as unknown as UiPreferences;
}

/**
 * The preference service (task 407): keeps the effective values, applies the theme, keeps the browser
 * copy and reconciles it with the server. It has no React in it; `PreferencesProvider` exposes it.
 *
 * Order of the values: server document, browser copy (while the server has no choice or the change is
 * not sent yet), station default, built-in default. A signed-out or offline change stays in the copy
 * and is sent after the next sign-in of the same user.
 */
export class PreferencesService {
  private readonly client: UiPreferencesClient;
  private readonly sendDelay: number;
  private readonly retryDelay: number;
  private copy: BrowserCopy;
  private state: PreferencesState;
  private readonly listeners = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | null = null;
  private controller: AbortController | null = null;
  /** Counts the changes of each key, so a change made while a send was on its way is not forgotten. */
  private readonly touched = new Map<string, number>();
  private clock = 0;
  private sending = false;
  private resend = false;
  private generation = 0;
  private attached = false;
  private media: MediaQueryList | null = null;

  constructor(options: ServiceOptions) {
    this.client = options.client;
    this.sendDelay = options.sendDelayMs ?? SEND_DELAY_MS;
    this.retryDelay = options.retryDelayMs ?? RETRY_DELAY_MS;
    this.copy = startingCopy();
    this.state = this.build('local', null, false);
    // Kept at once, so the theme written by `apply` is never taken for an explicit choice of this browser.
    writeCopy(this.copy);
    this.apply();
  }

  /** Whether `attach` was called: the provider reads the server for nobody only when no one else did first. */
  isAttached(): boolean {
    return this.attached;
  }

  // ---- reading ----

  getSnapshot = (): PreferencesState => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  private build(status: PreferencesStatus, conflict: PreferencesConflict | null, loaded: boolean): PreferencesState {
    return {
      user: this.copy.user,
      document: this.copy.document,
      defaults: this.copy.defaults,
      effective: effectiveOf(this.copy.document, this.copy.defaults, this.legacyTheme()),
      status,
      conflict,
      loaded,
    };
  }

  /** An explicit theme of this browser counts while the server has no choice of the person and none was made here. */
  private legacyTheme(): 'light' | 'dark' | null {
    const serverHasChoice = this.copy.revision !== null && this.copy.revision > 0 && this.copy.document?.theme !== undefined;
    return serverHasChoice ? null : this.copy.legacyTheme;
  }

  private publish(status: PreferencesStatus, conflict: PreferencesConflict | null = null, loaded = this.state.loaded): void {
    this.state = this.build(status, conflict, loaded);
    this.copy = {
      ...this.copy,
      effective: {
        theme: this.state.effective.theme,
        dashboardStyle: this.state.effective.dashboardStyle,
        density: this.state.effective.density,
        menuVariant: this.state.effective.menuVariant,
      },
    };
    writeCopy(this.copy);
    this.apply();
    for (const listener of this.listeners) listener();
  }

  // ---- the theme ----

  /** Puts the theme on the page and keeps `swr.theme` with the resolved value. */
  private apply(): void {
    const resolved = this.resolveTheme(this.state.effective.theme);
    document.documentElement.dataset['theme'] = resolved;
    writeLegacyTheme(resolved);
    if (this.state.effective.theme === 'system') this.watchSystem();
  }

  private resolveTheme(theme: 'light' | 'dark' | 'system'): 'light' | 'dark' {
    if (theme !== 'system') return theme;
    try {
      return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
    } catch {
      return 'light';
    }
  }

  private watchSystem(): void {
    if (this.media !== null) return;
    try {
      this.media = window.matchMedia('(prefers-color-scheme: dark)');
      this.media.addEventListener('change', () => {
        if (this.state.effective.theme === 'system') this.apply();
      });
    } catch {
      this.media = null;
    }
  }

  // ---- the person ----

  /**
   * Tells the service who is signed in (`null`: nobody, or authentication is off) and reads the
   * server. A copy of another user is discarded; the changes made here and not sent are laid over the
   * server's document and sent.
   */
  async attach(user: string | null): Promise<void> {
    this.attached = true;
    this.generation += 1;
    const generation = this.generation;
    this.clearTimer();
    this.controller?.abort();
    this.controller = new AbortController();
    const { signal } = this.controller;
    const stored = readCopy();
    if (stored !== null) this.copy = stored;
    if (user !== null && this.copy.user !== null && this.copy.user !== user) {
      // The copy of another person: nothing of it is shown or sent.
      this.copy = { ...this.copy, user: null, revision: null, document: null, pending: [], legacyTheme: null };
      this.touched.clear();
    }
    this.copy = { ...this.copy, user: user ?? this.copy.user };
    let answer;
    try {
      answer = await this.client.getUiPreferences({ signal });
    } catch {
      if (generation !== this.generation) return;
      this.publish(user === null ? 'local' : 'offline', null, true);
      if (user !== null) {
        // The read failed: ask again later, so the document of the server is read once it answers.
        this.clearTimer();
        this.timer = setTimeout(() => {
          this.timer = null;
          void this.attach(user);
        }, this.retryDelay);
      }
      return;
    }
    if (generation !== this.generation) return;
    const defaults = sanitizeDefaults(answer.defaults) ?? this.copy.defaults;
    if (answer.revision === null || user === null) {
      // Signed out, or the station keeps no preferences per user: the choices stay in this browser.
      this.copy = { ...this.copy, defaults, revision: null };
      this.publish('local', null, true);
      return;
    }
    const server = answer.preferences === null ? null : sanitize(answer.preferences);
    const pending = this.copy.pending;
    const document =
      pending.length === 0 ? (server ?? { ...EMPTY }) : applyPending(server, this.copy.document, pending);
    this.copy = { ...this.copy, user, defaults, revision: answer.revision, document };
    if (pending.length === 0) {
      this.copy = { ...this.copy, legacyTheme: null };
    }
    this.publish(pending.length === 0 ? 'synced' : 'pending', null, true);
    if (pending.length > 0) this.schedule(0);
  }

  // ---- changing ----

  /** Changes some choices. Kept in the copy at once and sent 2 s after the last change when someone is signed in. */
  update(patch: PreferencesPatch): void {
    const keys = keysOf(patch);
    if (keys.length === 0) return;
    const document: Record<string, unknown> = { ...(this.copy.document ?? EMPTY), schemaVersion: SCHEMA_VERSION };
    for (const key of ['dashboardStyle', 'theme', 'density', 'menuVariant', 'menu'] as const) {
      if (key in patch) document[key] = patch[key];
    }
    if (patch.dashboards !== undefined) {
      document['dashboards'] = { ...(this.copy.document?.dashboards ?? {}), ...patch.dashboards };
    }
    this.clock += 1;
    for (const key of keys) this.touched.set(key, this.clock);
    const pending = [...new Set([...this.copy.pending, ...keys])];
    // The choice the person made replaces an explicit theme the browser had before.
    const legacyTheme = 'theme' in patch ? null : this.copy.legacyTheme;
    this.copy = { ...this.copy, document: document as unknown as UiPreferences, pending, legacyTheme };
    const signedIn = this.copy.user !== null && this.copy.revision !== null;
    this.publish(signedIn ? 'pending' : 'local');
    if (signedIn) this.schedule(this.sendDelay);
  }

  /** Sends what waits now (the end of a layout edit). */
  flush(): Promise<void> {
    this.clearTimer();
    return this.send();
  }

  /** The person's answer to a conflict that two attempts could not settle. */
  async resolveConflict(keep: 'mine' | 'theirs'): Promise<void> {
    const conflict = this.state.conflict;
    if (conflict === null) return;
    this.touched.clear();
    if (keep === 'theirs') {
      this.copy = { ...this.copy, document: conflict.theirs, revision: conflict.revision, pending: [], legacyTheme: null };
      this.publish('synced');
      return;
    }
    this.copy = {
      ...this.copy,
      document: applyPending(conflict.theirs, this.copy.document, this.copy.pending),
      revision: conflict.revision,
    };
    this.publish('pending');
    await this.send(true);
  }

  // ---- sending ----

  private clearTimer(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
  }

  private schedule(delay: number): void {
    this.clearTimer();
    this.timer = setTimeout(() => {
      this.timer = null;
      void this.send();
    }, delay);
  }

  private scheduleRetry(): void {
    this.schedule(this.retryDelay);
  }

  /** Sends the whole document with the revision it is based on; one retry joined key by key after a stale revision. */
  private async send(afterConflict = false): Promise<void> {
    if (this.sending) {
      this.resend = true;
      return;
    }
    const { user, revision, document, pending } = this.copy;
    if (user === null || revision === null || document === null || pending.length === 0) return;
    this.sending = true;
    const generation = this.generation;
    const sentAt = new Map(this.touched);
    try {
      const saved = await this.client.saveUiPreferences(document, revision, { signal: this.controller?.signal ?? new AbortController().signal });
      if (generation !== this.generation) return;
      const left = this.copy.pending.filter((key) => (this.touched.get(key) ?? 0) !== (sentAt.get(key) ?? 0));
      for (const key of this.copy.pending) if (!left.includes(key)) this.touched.delete(key);
      this.copy = { ...this.copy, revision: saved.revision, pending: left };
      this.publish(left.length === 0 ? 'synced' : 'pending');
      if (left.length > 0) this.resend = true;
    } catch (error) {
      if (generation !== this.generation) return;
      await this.failed(error, afterConflict);
    } finally {
      this.sending = false;
    }
    if (this.resend && generation === this.generation) {
      this.resend = false;
      void this.send();
    }
  }

  private async failed(error: unknown, afterConflict: boolean): Promise<void> {
    if (isApiClientError(error) && error.status === 409 && error.code === STALE_REVISION_CODE) {
      const current = conflictOf(error.body);
      if (current !== null) {
        const theirs = (current.preferences === null ? null : sanitize(current.preferences)) ?? { ...EMPTY };
        if (afterConflict) {
          // The second refusal in a row: the person chooses.
          this.publish('conflict', { theirs, revision: current.revision });
          return;
        }
        // Take the current document, lay again only what was changed here and send once more.
        this.copy = {
          ...this.copy,
          revision: current.revision,
          document: applyPending(theirs, this.copy.document, this.copy.pending),
        };
        this.publish('pending');
        this.sending = false;
        await this.send(true);
        return;
      }
    }
    if (isApiClientError(error) && (error.status === 400 || error.status === 413)) {
      this.publish('rejected');
      return;
    }
    if (isApiClientError(error) && error.status === 401) {
      // The session ended: the changes stay for the next sign-in of the same person.
      this.publish('local');
      return;
    }
    this.publish('offline');
    this.scheduleRetry();
  }

  /** Stops the timers; the provider calls it when the interface is closed. */
  dispose(): void {
    this.generation += 1;
    this.clearTimer();
    this.controller?.abort();
    this.listeners.clear();
  }
}
