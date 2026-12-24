// SPDX-License-Identifier: GPL-3.0-or-later

import { canCompare, MAX_HISTORY_NAMES, type HistoryAnswer, type HistoryQuery, type HistoryRange, type SeriesHistory } from '../../../api/metricsHistory';

/**
 * The page's history service (ADR-044 decision 3: one batched history request per range). A widget tells the store which
 * series it draws for a range; the store gathers every name asked in the same moment, asks the server once per range (twenty
 * four names at most per request) and hands each widget its series. A widget never calls the API itself.
 */

/** Points asked for every chart of the page: enough for a phone and a 4K screen, small for the station. */
export const HISTORY_POINTS = 360;
/** Wait for the widgets of one render to ask before the request goes out, milliseconds. */
export const BATCH_DELAY_MS = 20;

/** What a request is for: the range and how many points a series is reduced to. */
export interface HistoryKey {
  readonly range: HistoryRange;
  readonly points: number;
}

const keyOf = (key: HistoryKey): string => `${key.range}/${String(key.points)}`;

export type HistoryStatus = 'idle' | 'loading' | 'ready' | 'error';

export interface RangeState {
  readonly status: HistoryStatus;
  readonly error: unknown;
  readonly series: ReadonlyMap<string, SeriesHistory>;
  /** Unix seconds of the range of the last answer; `null` before one. */
  readonly from: number | null;
  readonly to: number | null;
  readonly stepSeconds: number | null;
  /** Counts every answer, so a widget that appends live points can tell a new one. */
  readonly version: number;
}

const EMPTY: RangeState = { status: 'idle', error: null, series: new Map(), from: null, to: null, stepSeconds: null, version: 0 };

export type HistoryLoader = (query: HistoryQuery, signal: AbortSignal) => Promise<HistoryAnswer>;

interface Slot {
  readonly key: HistoryKey;
  state: RangeState;
  /** Names wanted by the widgets, with how many of them want each. */
  readonly wanted: Map<string, number>;
  timer: ReturnType<typeof setTimeout> | null;
  inFlight: boolean;
  again: boolean;
  controller: AbortController | null;
}

function seconds(time: string): number {
  return Math.floor(Date.parse(time) / 1000);
}

export class HistoryStore {
  private readonly slots = new Map<string, Slot>();
  private readonly listeners = new Set<() => void>();
  /** Requests made, for the tests and the measurements. */
  requests = 0;

  constructor(private readonly load: HistoryLoader) {}

  private slot(key: HistoryKey): Slot {
    const id = keyOf(key);
    let slot = this.slots.get(id);
    if (slot === undefined) {
      slot = { key, state: EMPTY, wanted: new Map(), timer: null, inFlight: false, again: false, controller: null };
      this.slots.set(id, slot);
    }
    return slot;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  stateOf(key: HistoryKey): RangeState {
    return this.slots.get(keyOf(key))?.state ?? EMPTY;
  }

  private emit(): void {
    for (const listener of [...this.listeners]) listener();
  }

  /** A widget wants these series for the range; the returned function gives them back. */
  want(key: HistoryKey, names: readonly string[]): () => void {
    const slot = this.slot(key);
    let missing = false;
    for (const name of names) {
      slot.wanted.set(name, (slot.wanted.get(name) ?? 0) + 1);
      if (!slot.state.series.has(name)) missing = true;
    }
    if (missing) this.schedule(slot);
    return () => {
      for (const name of names) {
        const count = (slot.wanted.get(name) ?? 1) - 1;
        if (count <= 0) slot.wanted.delete(name);
        else slot.wanted.set(name, count);
      }
    };
  }

  /** Reads every wanted series again (the page does it each minute, and a widget that resumes asks for it). */
  refresh(key?: HistoryKey): void {
    for (const slot of key === undefined ? [...this.slots.values()] : [this.slot(key)]) {
      if (slot.wanted.size > 0) this.schedule(slot, true);
    }
  }

  /** A request was asked for while this one was in flight (read after the await: the flag changes meanwhile). */
  private wantsAgain(slot: Slot): boolean {
    return slot.again;
  }

  private schedule(slot: Slot, all = false): void {
    if (all) this.pendingAll.add(slot);
    if (slot.inFlight) {
      slot.again = true;
      return;
    }
    if (slot.timer !== null) return;
    slot.timer = setTimeout(() => {
      slot.timer = null;
      void this.run(slot);
    }, BATCH_DELAY_MS);
  }

  private readonly pendingAll = new Set<Slot>();

  private async run(slot: Slot): Promise<void> {
    const { range, points } = slot.key;
    const all = this.pendingAll.delete(slot);
    const names = [...slot.wanted.keys()].filter((name) => all || !slot.state.series.has(name));
    if (names.length === 0) return;
    slot.inFlight = true;
    slot.again = false;
    const controller = new AbortController();
    slot.controller = controller;
    if (slot.state.status !== 'ready') {
      slot.state = { ...slot.state, status: 'loading', error: null };
      this.emit();
    }
    const chunks: string[][] = [];
    for (let index = 0; index < names.length; index += MAX_HISTORY_NAMES) chunks.push(names.slice(index, index + MAX_HISTORY_NAMES));
    try {
      const answers = await Promise.all(
        chunks.map((chunk) => {
          this.requests += 1;
          return this.load({ names: chunk, range, compare: canCompare(range), maxPoints: points }, controller.signal);
        }),
      );
      const series = new Map(all ? [] : slot.state.series);
      for (const answer of answers) for (const entry of answer.series) series.set(entry.name, entry);
      const first = answers[0];
      slot.state = {
        status: 'ready',
        error: null,
        series,
        from: first === undefined ? slot.state.from : seconds(first.from),
        to: first === undefined ? slot.state.to : seconds(first.to),
        stepSeconds: first?.stepSeconds ?? slot.state.stepSeconds,
        version: slot.state.version + 1,
      };
    } catch (error) {
      if (controller.signal.aborted) {
        slot.inFlight = false;
        return;
      }
      slot.state = { ...slot.state, status: slot.state.series.size > 0 ? 'ready' : 'error', error };
    }
    slot.inFlight = false;
    slot.controller = null;
    this.emit();
    if (this.wantsAgain(slot) && slot.state.status !== 'error') this.schedule(slot);
  }

  /** Cancels what is in flight and drops the listeners: the page left. */
  dispose(): void {
    for (const slot of this.slots.values()) {
      if (slot.timer !== null) clearTimeout(slot.timer);
      slot.timer = null;
      slot.controller?.abort();
    }
    this.listeners.clear();
  }
}
