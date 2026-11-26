// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isPipelineList } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import { PIPELINES_CHANNEL, type PipelineList } from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the list of instances needs from the application (the Configuration screen reads only this). */
export interface PipelineListServices {
  readonly api: Pick<ApiClient, 'getPipelines'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/**
 * What the screen needs from the application: the instances and their commands, and the configuration
 * the receptions are kept in (`pipelines.instances`, task 330) with the lists its settings choose from.
 */
export interface PipelineServices extends PipelineListServices {
  readonly api: Pick<
    ApiClient,
    | 'getPipelines'
    | 'getPipeline'
    | 'commandPipeline'
    | 'changePipelineParameters'
    | 'getConfig'
    | 'getConfigSchema'
    | 'validateConfigSection'
    | 'saveConfigSection'
    | 'getPlugins'
    | 'getPlugin'
    | 'getSdrDevices'
    | 'getSatellites'
  >;
}

export type PipelinesState =
  | { readonly status: 'loading'; readonly reload: () => void }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | { readonly status: 'ready'; readonly list: PipelineList; readonly reload: () => void };

/**
 * The instances: `GET /api/v1/pipelines` when the screen opens and after each action, and the
 * `pipelines.state` channel while it is connected. The channel is optional: without it the list is
 * exactly what the last request returned. A pushed list is shown until the next request answers.
 */
export function usePipelines({ api, socket }: PipelineListServices): PipelinesState {
  const load = useCallback((signal: AbortSignal) => api.getPipelines({ signal }), [api]);
  const request = useRequest(load);
  const [pushed, setPushed] = useState<PipelineList | null>(null);
  const [seen, setSeen] = useState(request.data);
  if (seen !== request.data) {
    // A new answer of the request replaces what was pushed before it.
    setSeen(request.data);
    setPushed(null);
  }

  useEffect(
    () =>
      socket.subscribe(PIPELINES_CHANNEL, isPipelineList, {
        onEvent: (event) => {
          setPushed(event.data);
        },
      }),
    [socket],
  );

  const { reload } = request;
  const list = pushed ?? request.data;
  if (list === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading', reload };
  }
  return { status: 'ready', list, reload };
}
