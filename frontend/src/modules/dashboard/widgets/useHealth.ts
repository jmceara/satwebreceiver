// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import type { SeriesHistory } from '../../../api/metricsHistory';
import { thresholdState, type ThresholdState } from '../../../shared/charts/historyModel';
import { computeHealth, type HealthScore } from '../data/healthScore';
import { useHistory, usePageData } from '../data/PageData';
import { liveValueOf } from './liveValue';

const PIPELINE_SERIES = ['pipeline.running', 'pipeline.packets_received', 'pipeline.packets_lost', 'pipeline.locked', 'pipeline.mer_db', 'pipeline.sync_losses'] as const;
const COMPUTER_SERIES = ['cpu.usage_percent', 'memory.used_percent', 'temperature.cpu_celsius', 'storage.volume0_used_percent', 'storage.volume1_used_percent', 'storage.volume2_used_percent'] as const;

function changeOf(answer: SeriesHistory | undefined): number | null {
  return answer?.summary.change ?? null;
}

export interface Health {
  readonly result: HealthScore;
  readonly waiting: boolean;
  /** Pipelines running now; `null`: unknown. */
  readonly running: number | null;
  readonly computer: readonly { readonly name: string; readonly state: ThresholdState | null }[];
  /** What the score was made from, over the last hour. */
  readonly packetsLost: number | null;
  readonly lockedShare: number | null;
  readonly merDb: number | null;
  readonly syncLosses: number | null;
}

/** The proposed score of the last hour (ADR-044 decision 7) with what it was made from: one source for the widget and the header. */
export function useHealth(available: ReadonlySet<string>): Health {
  const { monitor, catalogue } = usePageData();
  const names = useMemo(() => [...PIPELINE_SERIES, ...COMPUTER_SERIES].filter((name) => available.has(name)), [available]);
  const history = useHistory(names, '1h');
  const answers = history.series;
  const live = (name: string): number | null => (monitor.status === 'ready' ? liveValueOf(monitor.measurement(name)) : null);
  const running = live('pipeline.running') ?? answers.get('pipeline.running')?.latest?.value ?? null;
  const computer = COMPUTER_SERIES.filter((name) => available.has(name)).map((name) => {
    const info = catalogue.status === 'ready' ? catalogue.byName.get(name) : undefined;
    const value = live(name) ?? answers.get(name)?.latest?.value ?? null;
    return { name, state: thresholdState(value, info?.thresholds ?? null) };
  });
  const packetsLost = changeOf(answers.get('pipeline.packets_lost'));
  const lockedShare = answers.get('pipeline.locked')?.summary.mean ?? null;
  const merDb = answers.get('pipeline.mer_db')?.summary.mean ?? null;
  const syncLosses = changeOf(answers.get('pipeline.sync_losses'));
  const result = computeHealth({
    running,
    packetsReceived: changeOf(answers.get('pipeline.packets_received')),
    packetsLost,
    lockedShare,
    merDb,
    syncLosses,
    computer: computer.flatMap((entry) => (entry.state === null ? [] : [entry.state])),
  });
  return { result, waiting: history.status === 'idle' || (history.status === 'loading' && answers.size === 0), running, computer, packetsLost, lockedShare, merDb, syncLosses };
}
