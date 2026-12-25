// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useMemo, useState } from 'react';

import { usePageVisible } from '../../spectrum/useSpectrumStream';
import { liveValueOf } from '../widgets/liveValue';
import { useWidgetServices } from '../widgets/services';
import { CHAIN_CHANNEL, drawnStages, isChainMessage, rateOf, withSample, type ChainStageData, type DrawnStage, type InstanceChain, type Sample } from './chain';
import { usePageData } from './PageData';

export interface ChainView {
  /** `loading` until the first message; `lost` when the station stopped sending. */
  readonly status: 'loading' | 'ready' | 'lost';
  /** The reception drawn: the one that runs, else the first; `null` when no reception has a chain. */
  readonly chain: InstanceChain | null;
  readonly stages: readonly DrawnStage[];
  /** The numbers of a stage as the station sends them. */
  readonly raw: (stage: string) => ChainStageData | undefined;
  /** What a stage passed on per second in the last minute. */
  readonly rate: (stage: string) => number | null;
  /** The measurement of the station, which is one for all its receptions: `null` while more than one has a chain. */
  readonly live: (name: string) => number | null;
}

interface Received {
  readonly chain: InstanceChain | null;
  readonly alone: boolean;
  readonly samples: readonly Sample[];
}

/** The signal chain of the station, followed while the page is in front; *Pause* of the page holds it still. */
export function useChain(): ChainView {
  const { content } = useWidgetServices();
  const { monitor, paused } = usePageData();
  const following = usePageVisible() && !paused;
  const [latest, setLatest] = useState<Received | null>(null);
  const [lost, setLost] = useState(false);
  const { socket } = content;

  useEffect(() => {
    if (!following) return undefined;
    return socket.subscribe(CHAIN_CHANNEL, isChainMessage, {
      onEvent: (event) => {
        const { instances } = event.data;
        const chain = instances.find((entry) => entry.running) ?? instances[0] ?? null;
        const time = Date.now();
        setLost(false);
        setLatest((before) => ({
          chain,
          alone: instances.length === 1,
          samples:
            chain === null
              ? []
              : withSample(before?.chain?.instance === chain.instance ? before.samples : [], { time, run: chain.run, out: Object.fromEntries(chain.stages.map((stage) => [stage.stage, stage.out])) }),
        }));
      },
      onStale: () => {
        setLost(true);
      },
    });
  }, [socket, following]);

  return useMemo(() => {
    const chain = latest?.chain ?? null;
    const alone = latest?.alone === true;
    const live = (name: string) => (alone && monitor.status === 'ready' ? liveValueOf(monitor.measurement(name)) : null);
    return {
      status: lost ? 'lost' : latest === null ? 'loading' : 'ready',
      chain,
      stages: chain === null ? [] : drawnStages(chain, alone ? live : null),
      raw: (stage) => chain?.stages.find((entry) => entry.stage === stage),
      rate: (stage) => (chain?.running === true ? rateOf(latest?.samples ?? [], stage) : null),
      live,
    };
  }, [latest, lost, monitor]);
}
