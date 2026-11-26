// SPDX-License-Identifier: GPL-3.0-or-later

import { act } from '@testing-library/react';
import { vi } from 'vitest';

import schemaSample from '../../../tests/data/api/config-schema.json';
import { isConfigSchema } from '../api/guards';
import type { SocketSubscriber } from '../api/socket';
import type {
  ChannelEvent,
  ConfigDocument,
  ConfigField,
  ConfigSchema,
  PipelineDetail,
  PipelineList,
  PipelineSummary,
  PluginDetail,
  PluginSummary,
  SatelliteList,
  SdrDeviceList,
} from '../api/types';
import { PipelineManagerPage } from '../modules/pipeline-manager/PipelineManagerPage';
import type { PipelineServices } from '../modules/pipeline-manager/usePipelines';
import type { InterfaceMode } from '../shared/interfaceMode';
import type { LayoutStyleChoice } from '../shared/layoutStyle';
import { renderCollectionScreen } from './collection';

/**
 * The services of the Pipeline Manager over mocked endpoints (task 330): the instances and their
 * commands, the configuration that keeps them (`pipelines.instances` of the shared schema sample) and
 * the lists its settings choose from.
 */

if (!isConfigSchema(schemaSample)) throw new Error('unexpected sample');
export const INSTANCES_FIELD = schemaSample.fields.find((field) => field.key === 'pipelines.instances') as ConfigField;

export const SINCE = '2026-11-12T10:00:00.000Z';

const EMPTY_SATELLITES = {
  revision: '1',
  profiles: [],
  skipped: [],
  ignoredOverrides: [],
  selections: [],
  suggestion: null,
} as unknown as SatelliteList;

const EMPTY_DEVICES = { revision: 1, lastScan: null, scanIntervalSeconds: 5, devices: [], drivers: [] } as unknown as SdrDeviceList;

/** The stored entry of an instance the station lists: what `pipelines.instances` would say of it. */
export function storedOf(instance: PipelineSummary): Record<string, unknown> {
  return {
    plugin: instance.plugin,
    pipeline: instance.pipeline,
    source: { device: instance.source },
    satellite: instance.satellite,
    parameters: {},
    autostart: instance.autostart,
  };
}

export interface PipelineHarnessOptions {
  readonly list?: PipelineList | Error;
  readonly detail?: (name: string) => PipelineDetail;
  /** `pipelines.instances` as stored; by default, one entry per listed instance. */
  readonly stored?: Record<string, unknown>;
  readonly plugins?: readonly PluginSummary[];
  /** The detail of each plugin; a plugin absent here answers with no metadata. */
  readonly pluginDetails?: Readonly<Record<string, PluginDetail>>;
  readonly devices?: SdrDeviceList;
  readonly satellites?: SatelliteList;
  readonly playbackFiles?: Record<string, unknown>;
  /** The save of the configuration fails with this error. */
  readonly saveError?: Error;
}

export function pipelineHarness(options: PipelineHarnessOptions = {}) {
  const list = options.list ?? { instances: [] };
  const getPipelines = vi.fn<PipelineServices['api']['getPipelines']>(() => (list instanceof Error ? Promise.reject(list) : Promise.resolve(list)));
  const getPipeline = vi.fn<PipelineServices['api']['getPipeline']>((name) => {
    if (options.detail !== undefined) return Promise.resolve(options.detail(name));
    const found = list instanceof Error ? undefined : list.instances.find((instance) => instance.name === name);
    return found === undefined ? Promise.reject(new Error('unknown')) : Promise.resolve({ ...found, stages: [], history: [] });
  });
  const commandPipeline = vi.fn<PipelineServices['api']['commandPipeline']>((name) =>
    getPipeline(name).then((detail) => ({ ...detail, name, state: { name: 'Running', reason: null, since: SINCE } })),
  );
  const changeParameters = vi.fn<PipelineServices['api']['changePipelineParameters']>((name) => getPipeline(name));
  const stored =
    options.stored ?? (list instanceof Error ? {} : Object.fromEntries(list.instances.map((instance) => [instance.name, storedOf(instance)])));
  const schema: ConfigSchema = { ...(schemaSample as ConfigSchema), sections: ['pipelines'], fields: [INSTANCES_FIELD] };
  const document: ConfigDocument = {
    revision: '00ab-1',
    restartPending: [],
    settings: { pipelines: { instances: stored }, sdr: { playbackFiles: options.playbackFiles ?? {} } },
  };
  const validate = vi.fn<PipelineServices['api']['validateConfigSection']>(() => Promise.resolve({ valid: true, issues: [] }));
  const save = vi.fn<PipelineServices['api']['saveConfigSection']>(() =>
    options.saveError !== undefined
      ? Promise.reject(options.saveError)
      : Promise.resolve({ revision: '00ab-2', changedSections: ['pipelines'], restartPending: [], warnings: [] }),
  );
  const getPlugin = vi.fn<PipelineServices['api']['getPlugin']>((id) => {
    const found = options.pluginDetails?.[id];
    if (found !== undefined) return Promise.resolve(found);
    return Promise.resolve({ position: 0, id, name: id, protocol: id, version: '0.1.0', state: 'available', reasons: [], metadata: null });
  });
  const subscribers = new Set<SocketSubscriber<PipelineList>>();
  const subscribe = ((_channel: string, _accept: unknown, subscriber: SocketSubscriber<PipelineList>) => {
    subscribers.add(subscriber);
    return () => {
      subscribers.delete(subscriber);
    };
  }) as unknown as PipelineServices['socket']['subscribe'];
  let seq = 0;
  const emit = (data: PipelineList) => {
    seq += 1;
    const event: ChannelEvent<PipelineList> = { channel: 'pipelines.state', seq, time: SINCE, dropped: 0, data };
    act(() => {
      for (const subscriber of subscribers) subscriber.onEvent(event);
    });
  };
  const services: PipelineServices = {
    api: {
      getPipelines,
      getPipeline,
      commandPipeline,
      changePipelineParameters: changeParameters,
      getConfig: () => Promise.resolve(document),
      getConfigSchema: () => Promise.resolve(schema),
      validateConfigSection: validate,
      saveConfigSection: save,
      getPlugins: () => Promise.resolve({ contract: '1.0', plugins: [...(options.plugins ?? [])] }),
      getPlugin,
      getSdrDevices: () => Promise.resolve(options.devices ?? EMPTY_DEVICES),
      getSatellites: () => Promise.resolve(options.satellites ?? EMPTY_SATELLITES),
    },
    socket: { subscribe },
  };
  return { services, getPipelines, getPipeline, commandPipeline, changeParameters, getPlugin, validate, save, subscribers, emit };
}

export type PipelineHarness = ReturnType<typeof pipelineHarness>;

/** The `instances` value of the last save of the configuration. */
export function savedInstances(h: PipelineHarness): Record<string, unknown> | undefined {
  return (h.save.mock.calls.at(-1)?.[1] as { instances: Record<string, unknown> } | undefined)?.instances;
}

export const settle = () =>
  act(async () => {
    for (let step = 0; step < 10; step += 1) await Promise.resolve();
  });

export interface RenderOptions {
  readonly path?: string;
  readonly language?: 'pt-BR';
  readonly style?: LayoutStyleChoice;
  readonly mode?: InterfaceMode;
}

/** The Pipeline Manager at `/pipeline-manager/:item?/:section?`; an Advanced screen, so in that mode unless said. */
export async function renderPipelineManager(h: PipelineHarness, options: RenderOptions = {}) {
  const view = renderCollectionScreen(<PipelineManagerPage services={h.services} />, 'pipeline-manager', {
    mode: 'advanced',
    ...options,
  });
  await settle();
  await settle();
  return view;
}

/** The section shown now. */
export function shownSection(): HTMLElement {
  return document.querySelector('.detail-body') as HTMLElement;
}
