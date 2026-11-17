// SPDX-License-Identifier: GPL-3.0-or-later

import { previewUrl } from '../../api/products';

/** Most previews asked for at the same time (the interface never floods the station). */
export const MAX_CONCURRENT_FRAMES = 4;
/** Wait before a preview that was not ready is asked for once more, in milliseconds. */
export const NOT_READY_RETRY_MS = 10_000;
/** The status with which the server says a rendition is not made yet (`image.rendition_not_ready`). */
const NOT_READY_STATUS = 503;

/** Where a frame is: waiting its turn, being loaded, drawn from a bitmap, or given up. */
export type FrameState = 'pending' | 'loading' | 'ready' | 'missing';

export interface FrameProgress {
  readonly loaded: number;
  readonly missing: number;
  readonly total: number;
}

export interface PreloaderOptions {
  /** Most frames (bitmaps) kept; the newest ones when the series is longer. */
  readonly maxFrames: number;
  /** Address of the preview of a product. */
  readonly urlOf?: (id: string) => string;
  /** `fetch`; replaced by tests. */
  readonly fetcher?: (url: string, init: { readonly signal: AbortSignal }) => Promise<Response>;
  /** Turns the downloaded picture into a bitmap; `createImageBitmap` by default. */
  readonly decode?: (blob: Blob) => Promise<ImageBitmap>;
  readonly concurrency?: number;
  readonly retryDelayMs?: number;
}

/**
 * Loads the previews of the frames of an animation into `ImageBitmap`s: at most four requests at a
 * time, the newest frame first (it is the one that is shown while the rest arrives), and no more
 * bitmaps than the series is allowed. A preview that is not made yet (`503`) is asked for once more
 * after ten seconds and then given up; any other failure gives it up at once. Nothing is drawn in
 * place of a frame that is missing. `dispose` (or a new `load`) closes every bitmap and cancels
 * every request.
 */
export class FramePreloader {
  private readonly urlOf: (id: string) => string;
  private readonly fetcher: NonNullable<PreloaderOptions['fetcher']>;
  private readonly decode: NonNullable<PreloaderOptions['decode']>;
  private readonly concurrency: number;
  private readonly retryDelayMs: number;
  private readonly maxFrames: number;
  private readonly states = new Map<string, FrameState>();
  private readonly bitmaps = new Map<string, ImageBitmap>();
  private readonly retried = new Set<string>();
  private readonly listeners = new Set<() => void>();
  private readonly timers = new Set<ReturnType<typeof setTimeout>>();
  private queue: string[] = [];
  private active = 0;
  private generation = 0;
  private controller = new AbortController();
  private revision = 0;

  constructor(options: PreloaderOptions) {
    this.maxFrames = Math.max(1, options.maxFrames);
    this.urlOf = options.urlOf ?? previewUrl;
    this.fetcher = options.fetcher ?? ((url, init) => fetch(url, { signal: init.signal, credentials: 'same-origin' }));
    this.decode = options.decode ?? ((blob) => createImageBitmap(blob));
    this.concurrency = Math.min(MAX_CONCURRENT_FRAMES, Math.max(1, options.concurrency ?? MAX_CONCURRENT_FRAMES));
    this.retryDelayMs = options.retryDelayMs ?? NOT_READY_RETRY_MS;
  }

  /** Starts loading the frames `ids`, oldest first, and forgets the ones loaded before. */
  load(ids: readonly string[]): void {
    this.reset();
    const kept = ids.slice(Math.max(0, ids.length - this.maxFrames));
    for (const id of ids) this.states.set(id, kept.includes(id) ? 'pending' : 'missing');
    this.queue = [...kept].reverse();
    this.changed();
    this.pump();
  }

  /** Where the frame is. A frame that was never given is `missing`. */
  state(id: string): FrameState {
    return this.states.get(id) ?? 'missing';
  }

  /** The bitmap of a frame that is ready. */
  bitmap(id: string): ImageBitmap | null {
    return this.bitmaps.get(id) ?? null;
  }

  /** How many frames are loaded, given up, and in all. */
  progress(): FrameProgress {
    let loaded = 0;
    let missing = 0;
    for (const state of this.states.values()) {
      if (state === 'ready') loaded += 1;
      else if (state === 'missing') missing += 1;
    }
    return { loaded, missing, total: this.states.size };
  }

  /** A number that changes whenever a frame changes state (for `useSyncExternalStore`). */
  getVersion = (): number => this.revision;

  /** Calls `listener` whenever a frame changes state; returns the way to stop. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  /** Closes every bitmap and cancels every request; a new `load` starts over. */
  dispose(): void {
    this.reset();
    this.changed();
  }

  private reset(): void {
    this.generation += 1;
    this.controller.abort();
    this.controller = new AbortController();
    for (const timer of this.timers) clearTimeout(timer);
    this.timers.clear();
    for (const bitmap of this.bitmaps.values()) bitmap.close();
    this.bitmaps.clear();
    this.states.clear();
    this.retried.clear();
    this.queue = [];
    this.active = 0;
  }

  private changed(): void {
    this.revision += 1;
    for (const listener of this.listeners) listener();
  }

  private pump(): void {
    while (this.active < this.concurrency) {
      const id = this.queue.shift();
      if (id === undefined) return;
      this.active += 1;
      this.states.set(id, 'loading');
      void this.fetchFrame(id, this.generation);
    }
  }

  private async fetchFrame(id: string, generation: number): Promise<void> {
    let outcome: 'ready' | 'missing' | 'retry' = 'missing';
    let bitmap: ImageBitmap | null = null;
    try {
      const response = await this.fetcher(this.urlOf(id), { signal: this.controller.signal });
      if (response.status === NOT_READY_STATUS) outcome = 'retry';
      else if (response.ok) {
        bitmap = await this.decode(await response.blob());
        outcome = 'ready';
      }
    } catch {
      outcome = 'missing';
    }
    if (generation !== this.generation) {
      // The series changed or the page was left while this was on its way: nothing is kept.
      bitmap?.close();
      return;
    }
    this.active -= 1;
    if (outcome === 'ready' && bitmap !== null) {
      this.bitmaps.set(id, bitmap);
      this.states.set(id, 'ready');
    } else if (outcome === 'retry' && !this.retried.has(id)) {
      this.retried.add(id);
      this.states.set(id, 'pending');
      const timer = setTimeout(() => {
        this.timers.delete(timer);
        if (generation !== this.generation) return;
        this.queue.unshift(id);
        this.pump();
      }, this.retryDelayMs);
      this.timers.add(timer);
    } else {
      this.states.set(id, 'missing');
    }
    this.changed();
    this.pump();
  }
}
