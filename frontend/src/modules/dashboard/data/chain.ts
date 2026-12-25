// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The signal chain of the station (channel `pipelines.chain`, task 413) as style C draws it (task 414): the stages in the order of the
 * signal, each in its own unit, with what left it. Nothing is made up: a number the station does not count is `null`.
 */

export const CHAIN_CHANNEL = 'pipelines.chain';

export interface ChainReason {
  readonly reason: string;
  readonly count: number;
}

export interface ChainStageData {
  readonly stage: string;
  readonly state: 'counting' | 'notImplemented';
  readonly unit: string;
  readonly in: number | null;
  readonly out: number | null;
  readonly lost: readonly ChainReason[] | null;
  readonly dropped: readonly ChainReason[] | null;
  readonly events: readonly ChainReason[];
}

export interface InstanceChain {
  readonly instance: string;
  readonly pipeline: string;
  readonly run: number;
  readonly running: boolean;
  readonly stages: readonly ChainStageData[];
}

export interface ChainMessage {
  readonly instances: readonly InstanceChain[];
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null;
const isCount = (value: unknown): boolean => value === null || (typeof value === 'number' && Number.isFinite(value));
const isReasons = (value: unknown): boolean => Array.isArray(value) && value.every((entry) => isObject(entry) && typeof entry['reason'] === 'string' && typeof entry['count'] === 'number');

function isStage(value: unknown): boolean {
  return (
    isObject(value) &&
    typeof value['stage'] === 'string' &&
    (value['state'] === 'counting' || value['state'] === 'notImplemented') &&
    typeof value['unit'] === 'string' &&
    isCount(value['in']) &&
    isCount(value['out']) &&
    (value['lost'] === null || isReasons(value['lost'])) &&
    (value['dropped'] === null || isReasons(value['dropped'])) &&
    isReasons(value['events'])
  );
}

export function isChainMessage(value: unknown): value is ChainMessage {
  return (
    isObject(value) &&
    Array.isArray(value['instances']) &&
    value['instances'].every(
      (entry) => isObject(entry) && typeof entry['instance'] === 'string' && typeof entry['pipeline'] === 'string' && typeof entry['running'] === 'boolean' && Array.isArray(entry['stages']) && entry['stages'].every(isStage),
    )
  );
}

/** The stages style C draws. `packets` holds the packets and the files of the station: one stage puts the packets together into files. */
export type StageId = 'receiver' | 'demodulator' | 'frame-sync' | 'error-correction' | 'packets' | 'images' | 'storage';
export const STAGE_IDS: readonly StageId[] = ['receiver', 'demodulator', 'frame-sync', 'error-correction', 'packets', 'images', 'storage'];

export type LeakId = 'uncorrectable' | 'sequence_gap' | 'skipped' | 'incomplete' | 'notStored' | 'storageFailures' | 'samples' | 'other';

/** What left the chain at a stage: damage, or what a setting of the station leaves out. */
export interface Leak {
  readonly id: LeakId;
  readonly stage: StageId;
  readonly kind: 'lost' | 'dropped';
  readonly count: number;
  /** The part of what entered, 0 to 1; `null` when the two are not in the same unit. */
  readonly share: number | null;
}

export interface DrawnStage {
  readonly id: StageId;
  readonly counted: boolean;
  /** What the stage passed on, in its own unit, since the reception started. */
  readonly out: number | null;
  readonly leaks: readonly Leak[];
}

type Live = (name: string) => number | null;

/** What the settings of the station leave out has no counter in the chain; the station measures it for all its receptions together. */
export const NOT_STORED: readonly string[] = ['emwin', 'text', 'dcs', 'unknown', 'original_images'].map((kind) => `pipeline.products_skipped.${kind}`);

const share = (count: number, whole: number | null): number | null => (whole === null || whole <= 0 ? null : Math.min(1, count / whole));

/** The stages of one reception. `live` reads the measurements of the station, or nothing while more than one reception shares them. */
export function drawnStages(chain: InstanceChain, live: Live | null): readonly DrawnStage[] {
  const byId = new Map(chain.stages.map((entry) => [entry.stage, entry]));
  const read = (name: string) => live?.(name) ?? null;
  const drawn: DrawnStage[] = [];
  for (const id of STAGE_IDS) {
    const stage = byId.get(id);
    if (stage === undefined) continue;
    const leaks: Leak[] = [
      ...(stage.lost ?? []).map((entry): Leak => ({ id: entry.reason === 'uncorrectable' || entry.reason === 'sequence_gap' ? entry.reason : 'other', stage: id, kind: 'lost', count: entry.count, share: share(entry.count, stage.in) })),
      ...(stage.dropped ?? []).map((entry): Leak => ({ id: 'other', stage: id, kind: 'dropped', count: entry.count, share: share(entry.count, stage.in) })),
    ];
    let counted = stage.state === 'counting';
    let { out } = stage;
    if (id === 'packets') {
      const skipped = read('pipeline.vcdus_skipped');
      if (skipped !== null) leaks.push({ id: 'skipped', stage: id, kind: 'dropped', count: skipped, share: share(skipped, byId.get('error-correction')?.out ?? null) });
    } else if (id === 'images') {
      const incomplete = read('pipeline.images_discarded_incomplete');
      if (incomplete !== null) leaks.push({ id: 'incomplete', stage: id, kind: 'dropped', count: incomplete, share: out === null ? null : share(incomplete, out + incomplete) });
    } else if (id === 'storage') {
      const stored = read('pipeline.products_stored');
      if (stored !== null) {
        counted = true;
        out = stored;
        const failures = read('pipeline.storage_failures');
        if (failures !== null) leaks.push({ id: 'storageFailures', stage: id, kind: 'lost', count: failures, share: share(failures, stored + failures) });
        const left = NOT_STORED.map(read).filter((value): value is number => value !== null);
        if (left.length > 0) leaks.push({ id: 'notStored', stage: id, kind: 'dropped', count: left.reduce((sum, value) => sum + value, 0), share: null });
      }
    }
    drawn.push({ id, counted, out, leaks });
  }
  return drawn;
}

/** The largest damage of the chain by its share, or `null` when nothing was lost. */
export function worstLoss(stages: readonly DrawnStage[]): Leak | null {
  return stages
    .flatMap((stage) => stage.leaks)
    .filter((leak) => leak.kind === 'lost' && leak.count > 0 && leak.share !== null)
    .reduce<Leak | null>((worst, leak) => (worst === null || (leak.share ?? 0) > (worst.share ?? 0) ? leak : worst), null);
}

/** One reading of the outputs of the stages, to know how fast each one goes. */
export interface Sample {
  readonly time: number;
  readonly run: number;
  readonly out: Readonly<Record<string, number | null>>;
}

/** The rates come from the last minute, and from ten seconds at least: with less there is no rate yet. */
export const RATE_WINDOW_MS = 60_000;
export const RATE_LEAST_MS = 10_000;

export function withSample(samples: readonly Sample[], next: Sample): readonly Sample[] {
  const last = samples.at(-1);
  // Another run counts from zero again.
  if (last !== undefined && last.run !== next.run) return [next];
  return [...samples.filter((sample) => next.time - sample.time <= RATE_WINDOW_MS), next];
}

/** What a stage passed on per second. */
export function rateOf(samples: readonly Sample[], stage: string): number | null {
  const first = samples[0];
  const last = samples.at(-1);
  if (first === undefined || last === undefined || last.time - first.time < RATE_LEAST_MS) return null;
  const from = first.out[stage] ?? null;
  const to = last.out[stage] ?? null;
  return from === null || to === null || to < from ? null : ((to - from) * 1000) / (last.time - first.time);
}
