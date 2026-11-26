// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import detailSample from '../../../../tests/data/api/pipeline-detail.json';
import listSample from '../../../../tests/data/api/pipelines-list.json';
import { createApiClient } from '../../api/client';
import { ApiClientError } from '../../api/errors';
import { isPipelineDetail, isPipelineList } from '../../api/guards';
import type {
  PipelineDetail,
  PipelineList,
  PipelineParameter,
  PipelineSummary,
  PluginMetadata,
  PluginParameter,
  PluginPipeline,
  PluginSummary,
  SatelliteList,
  SdrDeviceList,
  StandardStateName,
} from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import {
  pipelineHarness,
  renderPipelineManager,
  savedInstances,
  settle,
  shownSection,
  SINCE,
  type PipelineHarness,
  type PipelineHarnessOptions,
  type RenderOptions,
} from '../../test/pipelineFixtures';

// The samples are verified by the backend tests (crates/swr-api/tests/pipelines.rs).
const LIST = listSample as PipelineList;
const DETAIL = detailSample as PipelineDetail;

function summary(name: string, state: StandardStateName = 'Stopped'): PipelineSummary {
  return {
    name,
    plugin: 'catalog',
    pipeline: 'catalog-chain',
    source: 'file:sn:one',
    satellite: null,
    autostart: false,
    state: { name: state, reason: null, since: SINCE },
    lastError: null,
  };
}

function parameter(partial: Partial<PipelineParameter> & Pick<PipelineParameter, 'key' | 'kind' | 'value'>): PipelineParameter {
  return { unit: null, default: partial.value, descriptionKey: `stage.test.${partial.key}_about`, live: true, ...partial };
}

/** A stage with one parameter of each kind, one that needs a restart, and one that decides the products. */
const TUNE_PARAMETERS: PipelineParameter[] = [
  parameter({ key: 'shift_hz', unit: 'Hz', kind: { type: 'float', min: -1000, max: 1000 }, value: 0 }),
  parameter({ key: 'decimation', kind: { type: 'integer', min: 1, max: 16, step: 1 }, value: 4 }),
  parameter({ key: 'invert', kind: { type: 'boolean' }, value: false }),
  parameter({ key: 'mode', kind: { type: 'enumeration', choices: ['fast', 'slow'] }, value: 'fast' }),
  parameter({ key: 'label', kind: { type: 'text', maxLen: 8 }, value: 'abc' }),
  parameter({ key: 'passband_hz', unit: 'Hz', kind: { type: 'float', min: 0, max: 5000 }, value: 400, live: false }),
];
const FILL_MISSING = parameter({
  key: 'fill_missing',
  kind: { type: 'boolean' },
  value: true,
  live: false,
  descriptionKey: 'stage.goes-hrit.file_reconstruction.fill_missing',
});

function richDetail(state: StandardStateName, withProducts = false): PipelineDetail {
  return {
    ...summary('main', state),
    stages: [
      {
        id: 'tune',
        kind: 'test.tune',
        name: 'Tuner',
        version: '1.2.0',
        state: { name: 'Running', reason: null, since: SINCE },
        parameters: TUNE_PARAMETERS,
      },
      ...(withProducts
        ? [{ id: 'files', kind: 'test.files', name: null, version: null, state: null, parameters: [FILL_MISSING] }]
        : []),
    ],
    history: [
      { sequence: 1, stage: null, previous: 'Available', next: 'Initializing', reason: null, time: SINCE },
      {
        sequence: 2,
        stage: 'tune',
        previous: 'Running',
        next: 'Warning',
        reason: { code: 'stage.recovering', key: 'pipelines.reason.recovering', stage: 'tune', attempt: 2 },
        time: SINCE,
      },
    ],
  };
}

const fileDevice = (name: string, state = 'free') => ({
  id: `file:sn:${name}`,
  driver: 'file',
  model: `File ${name}`,
  configured: true,
  detected: true,
  availability: { state, lifecycle: null, standardState: null, reason: null, owner: null },
});
/** The receivers of the samples: `one` and `two`; `offline` is not detected. */
const DEVICES = {
  revision: 1,
  lastScan: null,
  scanIntervalSeconds: 5,
  devices: [fileDevice('one'), fileDevice('two')],
  drivers: [],
} as unknown as SdrDeviceList;

const strip = (parameter: PipelineParameter): PluginParameter => ({
  key: parameter.key,
  kind: parameter.kind,
  unit: parameter.unit,
  default: parameter.default,
  descriptionKey: parameter.descriptionKey,
  live: parameter.live,
});

/** The plugin of the instances, with two pipelines and two satellites, so every reception setting is a choice. */
function catalogOptions(withProducts: boolean): PipelineHarnessOptions {
  const pipeline = (id: string): PluginPipeline => ({
    id,
    name: id,
    version: '1.0.0',
    contractVersion: 1,
    links: [],
    stages: [
      { id: 'tune', kind: 'test.tune', inputs: [], outputs: [], parameters: TUNE_PARAMETERS.map(strip) },
      ...(withProducts ? [{ id: 'files', kind: 'test.files', inputs: [], outputs: [], parameters: [strip(FILL_MISSING)] }] : []),
    ],
  });
  const metadata: PluginMetadata = {
    id: 'catalog',
    name: 'Catalog',
    version: '0.1.0',
    description: 'A test plugin.',
    protocol: 'catalog',
    supportedSatellites: ['test-satellite', 'sat-2'],
    capabilities: [],
    hardwareRequirements: { minSampleRate: 1, minBandwidthHz: 1, platforms: [] },
    configurationParameters: [],
    availablePipelines: [pipeline('catalog-chain'), pipeline('other-chain')],
    outputFormats: [],
    dependencies: [],
    compatibility: { pluginContract: '1.0', pipelineContract: 1, stageContract: '1.0', validatedPlatforms: [] },
  };
  const plugin = (id: string, name: string): PluginSummary => ({ position: 0, id, name, protocol: id, version: '0.1.0', state: 'available', reasons: [] });
  const profile = (id: string, name: string) => ({ profile: { id, name }, effectiveTransmissions: [], suggested: false, selectedBy: [] });
  return {
    plugins: [plugin('catalog', 'Catalog'), plugin('other', 'Other')],
    pluginDetails: { catalog: { ...plugin('catalog', 'Catalog'), metadata } },
    satellites: {
      revision: '1',
      profiles: [profile('test-satellite', 'Test satellite'), profile('sat-2', 'Satellite 2')],
      skipped: [],
      ignoredOverrides: [],
      selections: [],
      suggestion: null,
    } as unknown as SatelliteList,
  };
}

function harness(list: PipelineList | Error = LIST, detail?: (name: string) => PipelineDetail, more: PipelineHarnessOptions = {}): PipelineHarness {
  return pipelineHarness({
    list,
    detail: detail ?? ((name) => {
      const found = list instanceof Error ? undefined : list.instances.find((instance) => instance.name === name);
      if (found === undefined) throw new Error('unknown');
      return { ...DETAIL, ...found };
    }),
    devices: DEVICES,
    ...more,
  });
}

/** A harness whose instance `main` is in `state` and whose detail has the stage with every kind of parameter. */
function parameterHarness(state: StandardStateName, more: PipelineHarnessOptions = {}, withProducts = false): PipelineHarness {
  return harness({ instances: [summary('main', state)] }, () => richDetail(state, withProducts), more);
}

const open = (h: PipelineHarness, options: RenderOptions = {}) => renderPipelineManager(h, options);

/** The row of an instance in the list. */
function rowOf(name: string): HTMLElement {
  const row = [...document.querySelectorAll<HTMLElement>('.collection-row, .levels-row')].find(
    (candidate) => candidate.querySelector('.collection-row-name, .levels-row-name')?.textContent === name,
  );
  if (row === undefined) throw new Error(`no row ${name}`);
  return row;
}

/** The header of the chosen instance. */
const header = () => document.querySelector('.collection-item-header') as HTMLElement;

async function openInstance(name: string) {
  fireEvent.click(rowOf(name));
  await settle();
  await settle();
}

async function openSection(label: string) {
  fireEvent.click(screen.getByRole('tab', { name: label }));
  await settle();
  await settle();
}

/** Opens every closed group of the Settings section. */
function openGroups() {
  for (const toggle of document.querySelectorAll<HTMLButtonElement>('.detail-group-toggle[aria-expanded="false"]')) fireEvent.click(toggle);
}

const saveBar = () => screen.getByRole('group', { name: 'Save the settings of this item' });

async function pressSave() {
  fireEvent.click(within(saveBar()).getByRole('button', { name: 'Save' }));
  await settle();
  await settle();
}

describe('the pipeline samples', () => {
  it('are accepted by the guards and refused when a field is wrong', () => {
    expect(isPipelineList(LIST)).toBe(true);
    expect(isPipelineDetail(DETAIL)).toBe(true);
    expect(isPipelineList({ instances: [] })).toBe(true);
    expect(isPipelineList({})).toBe(false);
    const [first] = LIST.instances;
    expect(isPipelineList({ instances: [{ ...first, state: { name: 'Busy', reason: null, since: 'x' } }] })).toBe(false);
    expect(isPipelineList({ instances: [{ ...first, autostart: 'yes' }] })).toBe(false);
    expect(isPipelineList({ instances: [{ ...first, lastError: { code: 1 } }] })).toBe(false);
    // `restartNeeded` (task 232) is a boolean, absent from an older server.
    expect(LIST.instances.every((instance) => instance.restartNeeded === false)).toBe(true);
    expect(isPipelineList({ instances: [{ ...first, restartNeeded: 'yes' }] })).toBe(false);
    const older: Record<string, unknown> = { ...first };
    delete older['restartNeeded'];
    expect(isPipelineList({ instances: [older] })).toBe(true);
    expect(isPipelineDetail({ ...DETAIL, history: 'none' })).toBe(false);
    expect(isPipelineDetail({ ...DETAIL, stages: [{ id: 'a' }] })).toBe(false);
    expect(isPipelineDetail({ ...DETAIL, history: [{ sequence: 1, stage: null, previous: 'Available', next: 'Nope', reason: null, time: 't' }] })).toBe(false);
    const withoutStages: Record<string, unknown> = { ...DETAIL };
    delete withoutStages['stages'];
    expect(isPipelineDetail(withoutStages)).toBe(false);
  });

  it('are what the client reads and the commands it sends', async () => {
    const calls: { url: string; method: string | undefined; body: unknown }[] = [];
    const fetchMock = vi.fn<typeof fetch>((url, init) => {
      const path = url as string;
      calls.push({ url: path, method: init?.method, body: init?.body });
      return Promise.resolve(new Response(JSON.stringify(path.endsWith('/pipelines') ? LIST : DETAIL), { status: 200 }));
    });
    const client = createApiClient({ fetch: fetchMock });
    expect((await client.getPipelines()).instances).toHaveLength(4);
    expect((await client.getPipeline('main')).name).toBe('main');
    await client.commandPipeline('main', 'restart');
    await client.changePipelineParameters('main', [{ stage: 'shift', key: 'shift_hz', value: 5 }]);
    expect(calls.map((call) => [call.method ?? 'GET', call.url])).toEqual([
      ['GET', '/api/v1/pipelines'],
      ['GET', '/api/v1/pipelines/main'],
      ['POST', '/api/v1/pipelines/main/restart'],
      ['PUT', '/api/v1/pipelines/main/parameters'],
    ]);
    expect(calls[3]?.body).toBe(JSON.stringify({ changes: [{ stage: 'shift', key: 'shift_hz', value: 5 }] }));
  });
});

describe('the Pipeline Manager list', () => {
  it('lists every instance with its plugin, source, satellite and state', async () => {
    await open(harness());
    expect(screen.getByRole('heading', { level: 1, name: 'Pipeline Manager' })).toBeInTheDocument();
    const list = screen.getByRole('list', { name: 'Pipeline Manager' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(4);
    expect(rowOf('main')).toHaveTextContent('catalog / catalog-chain');
    expect(rowOf('main')).toHaveTextContent('Available');
    await openInstance('main');
    expect(header()).toHaveTextContent('Autostart');
    expect(shownSection()).toHaveTextContent('file:sn:one');
    expect(shownSection()).toHaveTextContent('test-satellite');
  });

  it('shows the reason and the last error of an instance in Error, translated', async () => {
    await open(harness());
    const broken = rowOf('broken');
    expect(broken).toHaveTextContent('Error');
    expect(broken).toHaveTextContent('The pipeline could not be built from its definition.');
    // `broken` is the first instance: its last error is the alert of the detail.
    expect(header()).toHaveTextContent('The definition of this instance is not valid. Check the configuration.');
  });

  it('shows the code of a reason whose key has no translation, and no satellite as none', async () => {
    const odd: PipelineSummary = {
      ...summary('odd', 'Warning'),
      autostart: false,
      state: { name: 'Warning', reason: { code: 'stage.something_new', key: 'pipelines.reason.unheard', stage: null, attempt: null }, since: SINCE },
    };
    await open(harness({ instances: [odd] }));
    const row = rowOf('odd');
    expect(row).toHaveTextContent('Warning');
    expect(row).toHaveTextContent('stage.something_new');
    const satellite = within(shownSection()).getByText('Satellite').closest('div') as HTMLElement;
    expect(satellite).toHaveTextContent('none');
    expect(header()).toHaveTextContent('Manual start');
  });

  it.each(['Available', 'Initializing', 'Running', 'Warning', 'Stopped', 'Error', 'Not Implemented', 'Unsupported'] as const)(
    'shows the %s state by its exact name',
    async (state) => {
      const reason = { code: 'x.y', key: 'pipelines.reason.noInput', stage: null, attempt: null };
      const instance = { ...summary('one', state), state: { name: state, reason: ['Warning', 'Error'].includes(state) ? reason : null, since: SINCE } };
      await open(harness({ instances: [instance] }));
      expect(rowOf('one')).toHaveTextContent(state);
    },
  );

  it('says where instances are declared when none is configured, and lists nothing', async () => {
    await open(harness({ instances: [] }));
    expect(screen.getByText('No pipeline instance is configured')).toBeInTheDocument();
    expect(screen.getByText(/Use New reception to declare one/u)).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Pipeline Manager' })).toBeNull();
  });

  it('offers New reception, which opens its dialog here', async () => {
    await open(harness({ instances: [] }));
    fireEvent.click(screen.getByRole('button', { name: 'New reception' }));
    await settle();
    expect(screen.getByRole('dialog', { name: 'New reception' })).toBeInTheDocument();
  });

  it('shows an error block with a retry when the list cannot be read', async () => {
    const h = harness(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'x', status: null }));
    await open(h);
    expect(document.querySelector('.alert.error')).not.toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(h.getPipelines).toHaveBeenCalledTimes(2);
  });

  it('updates the list from the pipelines.state channel and unsubscribes when left', async () => {
    const h = harness();
    const view = await open(h);
    expect(h.subscribers.size).toBe(1);
    h.emit({ instances: LIST.instances.map((instance) => (instance.name === 'rival' ? { ...instance, state: { name: 'Running', reason: null, since: SINCE } } : instance)) });
    expect(rowOf('rival')).toHaveTextContent('Running');
    expect(rowOf('main')).toHaveTextContent('Available');
    view.unmount();
    expect(h.subscribers.size).toBe(0);
  });

  it('reads the detail again when the state of the open instance changes in a message', async () => {
    const h = harness();
    await open(h);
    await openInstance('main');
    const before = h.getPipeline.mock.calls.filter(([name]) => name === 'main').length;
    h.emit({ instances: LIST.instances.map((instance) => (instance.name === 'main' ? { ...instance, state: { name: 'Running', reason: null, since: SINCE } } : instance)) });
    await settle();
    expect(h.getPipeline.mock.calls.filter(([name]) => name === 'main').length).toBe(before + 1);
    expect(screen.getAllByText('Running').length).toBeGreaterThan(0);
  });

  it('still works from the requests when the socket is not connected', async () => {
    const h = harness();
    h.services.socket.subscribe = () => () => undefined;
    await open(h);
    expect(rowOf('main')).toBeInTheDocument();
  });
});

describe('the detail of an instance', () => {
  it('shows the stages, saying when they were not built yet, and an empty history', async () => {
    const h = harness();
    await open(h, { path: '/pipeline-manager/main/stages' });
    expect(screen.getByRole('heading', { level: 2, name: 'main' })).toBeInTheDocument();
    const stages = shownSection();
    expect(within(stages).getByText('convert (not built yet)')).toBeInTheDocument();
    expect(within(stages).getByText('engine.frequency_shift')).toBeInTheDocument();
    expect(within(stages).getAllByText(/not built yet/u)).toHaveLength(3);
    await openSection('State history');
    expect(screen.getByText('No state change was recorded in this run.')).toBeInTheDocument();
    await openSection('Settings');
    openGroups();
    expect(screen.getByLabelText('shift_hz')).toHaveValue('0');
  });

  it('shows the name and version of a built stage, its state and the history, newest first', async () => {
    const h = parameterHarness('Running');
    await open(h, { path: '/pipeline-manager/main/stages' });
    expect(within(shownSection()).getByText('tune: Tuner 1.2.0')).toBeInTheDocument();
    expect(within(shownSection()).getByText('Running')).toBeInTheDocument();
    await openSection('State history');
    const items = [...shownSection().querySelectorAll('li')];
    expect(items[0]).toHaveTextContent('tune: Running → Warning');
    expect(items[0]).toHaveTextContent('Recovering stage tune (attempt 2).');
    expect(items[1]).toHaveTextContent('pipeline: Available → Initializing');
  });

  it('shows the flow with the state of the receiver in the Overview', async () => {
    await open(harness(), { path: '/pipeline-manager/main' });
    const flow = screen.getByRole('list', { name: 'Flow' });
    expect(within(flow).getAllByRole('listitem').map((step) => step.textContent)).toEqual([
      'Receiver (free)',
      'Demodulation',
      'Decoding',
      'Products',
    ]);
    expect(within(shownSection()).getByRole('link', { name: 'file:sn:one' })).toHaveAttribute('href', '/sdr-manager/file%3Asn%3Aone');
  });

  it('marks an instance whose saved configuration waits for a restart, in the list and the detail (task 232)', async () => {
    const marked: PipelineSummary = { ...summary('main', 'Running'), restartNeeded: true };
    await open(harness({ instances: [marked, summary('other')] }, (name) => ({ ...richDetail('Running'), name, restartNeeded: name === 'main' })));
    const alert = screen.getByText('Restart needed', { selector: '.alert-title' }).closest('.alert');
    expect(alert).toHaveTextContent('restart it to apply the saved configuration');
    expect(within(shownSection()).getByText('Restart needed')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Restart' })).toBeEnabled();
    await openInstance('other');
    expect(screen.queryByText('Restart needed', { selector: '.alert-title' })).toBeNull();
  });

  it('keeps the last error of the instance visible', async () => {
    const h = harness();
    await open(h);
    const alert = screen.getByText('Last error', { selector: '.alert-title' }).closest('.alert');
    expect(alert).toHaveTextContent('The definition of this instance is not valid. Check the configuration.');
    expect(within(shownSection()).getByText(/No plugin `absent` is registered\./u)).toBeInTheDocument();
  });

  it('links the alert to the receiver when the source is not ready', async () => {
    await open(harness(), { path: '/pipeline-manager/offline' });
    const alert = screen.getByText('The receiver is not ready', { selector: '.alert-title' }).closest('.alert') as HTMLElement;
    expect(alert).toHaveTextContent('The receiver of this reception is not detected.');
    expect(within(alert).getByRole('link', { name: 'Open the receiver' })).toHaveAttribute('href', '/sdr-manager/file%3Asn%3Aoffline');
    await openInstance('main');
    expect(screen.queryByRole('link', { name: 'Open the receiver' })).toBeNull();
  });

  it('links the last error to the receiver when the station says the source is not ready', async () => {
    const waiting: PipelineSummary = {
      ...summary('main', 'Error'),
      lastError: { code: 'pipeline.source_not_ready', message: 'not ready', time: SINCE },
    };
    await open(harness({ instances: [waiting] }));
    const alert = screen.getByText('Last error', { selector: '.alert-title' }).closest('.alert') as HTMLElement;
    expect(alert).toHaveTextContent('The source of this instance is not ready.');
    expect(within(alert).getByRole('link', { name: 'Open the receiver' })).toHaveAttribute('href', '/sdr-manager/file%3Asn%3Aone');
  });

  it('shows the translated error when the detail cannot be read', async () => {
    const h = harness();
    h.getPipeline.mockImplementation(() =>
      Promise.reject(
        new ApiClientError({ kind: 'api', code: 'pipeline.unknown_instance', message: 'x', status: 404, errorClass: 'not_found', requestId: 'req-1', fields: [] }),
      ),
    );
    await open(h, { path: '/pipeline-manager/main/stages' });
    expect(screen.getByText(/That pipeline instance does not exist\./u)).toBeInTheDocument();
  });
});

describe('the commands', () => {
  it.each([
    ['Start', 'start'],
    ['Stop', 'stop'],
    ['Restart', 'restart'],
  ] as const)('%s sends the command, shows the new state and reads the list again', async (label, command) => {
    const h = harness({ instances: [summary('main', command === 'start' ? 'Stopped' : 'Running')] }, () => richDetail('Running'));
    await open(h, { path: '/pipeline-manager/main/stages' });
    fireEvent.click(within(header()).getByRole('button', { name: label }));
    await settle();
    await settle();
    expect(h.commandPipeline).toHaveBeenCalledWith('main', command);
    expect(h.getPipelines.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(within(shownSection()).getByText('tune: Tuner 1.2.0')).toBeInTheDocument();
    expect(header()).toHaveTextContent('Running');
  });

  it('disables the buttons while the request runs and Start while the instance runs', async () => {
    const h = harness({ instances: [summary('main', 'Stopped')] }, () => richDetail('Stopped'));
    let release: (value: PipelineDetail) => void = () => undefined;
    h.commandPipeline.mockImplementation(() => new Promise<PipelineDetail>((resolve) => { release = resolve; }));
    await open(h);
    const button = (name: string) => within(header()).getByRole('button', { name });
    fireEvent.click(button('Stop'));
    await settle();
    expect(button('Start')).toBeDisabled();
    expect(button('Stop')).toBeDisabled();
    expect(button('Restart')).toBeDisabled();
    release(richDetail('Running'));
    await settle();
    await settle();
    expect(button('Start')).toBeDisabled();
    expect(button('Stop')).toBeEnabled();
  });

  it('shows the translated message of a failed command and keeps the instance on screen', async () => {
    const h = harness();
    h.commandPipeline.mockRejectedValue(
      new ApiClientError({ kind: 'api', code: 'pipeline.source_not_ready', message: 'x', status: 503, errorClass: 'temporarily_unavailable', requestId: 'r', fields: [] }),
    );
    await open(h);
    await openInstance('main');
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    await settle();
    await settle();
    expect(screen.getByText('The command failed')).toBeInTheDocument();
    expect(screen.getByText(/The source of this instance is not ready\. Check the device and try again\./u)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Start' })).toBeEnabled();
  });

  it('shows the server text when the source is in use, because it names the owner', async () => {
    const h = harness();
    h.commandPipeline.mockRejectedValue(
      new ApiClientError({ kind: 'api', code: 'pipeline.source_in_use', message: 'The source file:sn:one is used by instance rival.', status: 409, errorClass: 'conflict', requestId: 'r', fields: [] }),
    );
    await open(h);
    await openInstance('main');
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    await settle();
    await settle();
    expect(screen.getByText(/The source is already used by another instance: The source file:sn:one is used by instance rival\./u)).toBeInTheDocument();
  });

  it('configures, starts and stops one instance entirely from here', async () => {
    const h = parameterHarness('Stopped');
    await open(h, { path: '/pipeline-manager/main/settings' });
    fireEvent.change(screen.getByLabelText('Start'), { target: { value: 'station' } });
    await pressSave();
    fireEvent.click(screen.getByRole('button', { name: 'Save the change' }));
    await settle();
    await settle();
    expect(savedInstances(h)?.['main']).toMatchObject({ autostart: true, source: { device: 'file:sn:one' } });
    fireEvent.click(within(header()).getByRole('button', { name: 'Start' }));
    await settle();
    expect(h.commandPipeline).toHaveBeenLastCalledWith('main', 'start');
    fireEvent.click(within(header()).getByRole('button', { name: 'Stop' }));
    await settle();
    expect(h.commandPipeline).toHaveBeenLastCalledWith('main', 'stop');
  });
});

describe('the parameter form', () => {
  const input = (label: RegExp | string) => screen.getByLabelText(label);

  async function openSettings(h: PipelineHarness, options: RenderOptions = {}) {
    await open(h, { path: '/pipeline-manager/main/settings', ...options });
    openGroups();
  }

  it('builds one control per descriptor with its limits, unit and description', async () => {
    await openSettings(parameterHarness('Stopped'));
    const shift = input('shift_hz');
    expect(shift).toHaveAttribute('min', '-1000');
    expect(shift).toHaveAttribute('max', '1000');
    expect(shift.closest('.detail-setting')).toHaveTextContent('Hz');
    const decimation = input('decimation');
    expect(decimation).toHaveAttribute('step', '1');
    expect(decimation).toHaveValue('4');
    expect(screen.getByRole('switch', { name: /invert/u })).not.toBeChecked();
    const mode = input('mode');
    expect(within(mode).getAllByRole('option').map((option) => option.textContent)).toEqual(['fast', 'slow']);
    expect(input('label')).toHaveAttribute('maxlength', '8');
    expect(input('label')).toHaveValue('abc');
    // No translation for the description key: the key is the label, the default is the help, and the key shows under the label.
    expect(shift.closest('.detail-setting')).toHaveTextContent('Default: 0.');
    expect(shift.closest('.detail-setting')).toHaveTextContent('tune.shift_hz');
  });

  it('sends only the values that changed, in one request, and clears the edits', async () => {
    const h = parameterHarness('Stopped');
    await openSettings(h);
    expect(within(saveBar()).getByRole('button', { name: 'Save' })).toBeDisabled();
    fireEvent.change(input('shift_hz'), { target: { value: '250.5' } });
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    fireEvent.click(screen.getByRole('switch', { name: /invert/u }));
    fireEvent.change(input('mode'), { target: { value: 'slow' } });
    fireEvent.change(input('label'), { target: { value: 'xyz' } });
    expect(saveBar()).toHaveTextContent('5 unsaved changes');
    await pressSave();
    expect(h.changeParameters).toHaveBeenCalledTimes(1);
    expect(h.changeParameters.mock.calls[0]?.[0]).toBe('main');
    expect(h.changeParameters.mock.calls[0]?.[1]).toEqual([
      { stage: 'tune', key: 'shift_hz', value: 250.5 },
      { stage: 'tune', key: 'decimation', value: 8 },
      { stage: 'tune', key: 'invert', value: true },
      { stage: 'tune', key: 'mode', value: 'slow' },
      { stage: 'tune', key: 'label', value: 'xyz' },
    ]);
    expect(h.save).not.toHaveBeenCalled();
    expect(saveBar()).toHaveTextContent('No unsaved changes');
  });

  it('does not count a field edited back to its value as a change', async () => {
    await openSettings(parameterHarness('Stopped'));
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    expect(saveBar()).toHaveTextContent('1 unsaved change');
    fireEvent.change(input('decimation'), { target: { value: '4' } });
    expect(saveBar()).toHaveTextContent('No unsaved changes');
  });

  it('checks the limits lightly and blocks the save until the value is right', async () => {
    await openSettings(parameterHarness('Stopped'));
    const save = () => within(saveBar()).getByRole('button', { name: 'Save' });
    fireEvent.change(input('decimation'), { target: { value: '99' } });
    expect(screen.getByText('Enter a value from 1 to 16.')).toBeInTheDocument();
    expect(save()).toBeDisabled();
    fireEvent.change(input('decimation'), { target: { value: '2.5' } });
    expect(screen.getByText('Enter a whole number.')).toBeInTheDocument();
    fireEvent.change(input('decimation'), { target: { value: '' } });
    expect(save()).toBeDisabled();
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    expect(save()).toBeEnabled();
  });

  it('saves a parameter that needs a restart in the configuration while the instance runs, confirmed, and offers the restart', async () => {
    const h = parameterHarness('Running');
    await openSettings(h);
    const passband = input('passband_hz');
    expect(passband).toBeEnabled();
    expect(passband.closest('.detail-setting')).toHaveTextContent('While the reception runs, a change applies when it restarts.');
    fireEvent.change(passband, { target: { value: '800' } });
    await pressSave();
    // The station asks first: the instances affect the reception.
    fireEvent.click(screen.getByRole('button', { name: 'Save the change' }));
    await settle();
    await settle();
    expect(h.changeParameters).not.toHaveBeenCalled();
    expect(savedInstances(h)?.['main']).toMatchObject({ parameters: { tune: { passband_hz: 800 } } });
    // The list read again says the saved configuration waits for a restart: the alert says so and Restart is there.
    h.emit({ instances: [{ ...summary('main', 'Running'), restartNeeded: true }] });
    await settle();
    expect(screen.getByText('Restart needed', { selector: '.alert-title' })).toBeInTheDocument();
    expect(within(header()).getByRole('button', { name: 'Restart' })).toBeEnabled();
  });

  it('changes a live parameter of a running instance at once, without the configuration save', async () => {
    const h = parameterHarness('Running');
    await openSettings(h);
    expect(input('shift_hz').closest('.detail-setting')).not.toHaveTextContent('applies when it restarts');
    fireEvent.change(input('shift_hz'), { target: { value: '12' } });
    await pressSave();
    expect(h.changeParameters).toHaveBeenCalledWith('main', [{ stage: 'tune', key: 'shift_hz', value: 12 }]);
    expect(h.save).not.toHaveBeenCalled();
  });

  it('shows the translated reason when the server refuses the change and keeps the edits', async () => {
    const h = parameterHarness('Stopped');
    h.changeParameters.mockRejectedValue(
      new ApiClientError({ kind: 'api', code: 'pipeline.restart_required', message: 'x', status: 409, errorClass: 'conflict', requestId: 'r', fields: [] }),
    );
    await openSettings(h);
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    await pressSave();
    expect(screen.getByText('The settings were not saved')).toBeInTheDocument();
    expect(screen.getByText(/The parameters were not saved: .*cannot change while the instance runs/u)).toBeInTheDocument();
    expect(input('decimation')).toHaveValue('8');
  });

  it('puts the problem the configuration finds in a parameter on its field', async () => {
    const h = parameterHarness('Running');
    h.validate.mockResolvedValue({
      valid: false,
      issues: [{ path: 'pipelines.instances.main.parameters.tune.passband_hz', severity: 'error', code: 'pipeline.parameter_range', message: 'out of range' }],
    } as never);
    await openSettings(h);
    fireEvent.change(input('passband_hz'), { target: { value: '800' } });
    await pressSave();
    expect(h.save).not.toHaveBeenCalled();
    expect(input('passband_hz')).toHaveAttribute('aria-invalid', 'true');
  });

  it('says so when no stage has a parameter', async () => {
    const h = harness();
    h.getPipeline.mockImplementation(() => Promise.resolve({ ...DETAIL, stages: DETAIL.stages.map((stage) => ({ ...stage, parameters: [] })) }));
    await open(h, { path: '/pipeline-manager/main/settings' });
    openGroups();
    expect(screen.queryByText(/Parameters of stage/u)).toBeNull();
    // The reception group is still there.
    expect(screen.getByLabelText('Receiver')).toBeInTheDocument();
  });

  it('shows only the reception group and Fill missing lines in the Simple mode, with the hidden count', async () => {
    await openSettings(parameterHarness('Stopped', catalogOptions(true), true), { mode: 'simple' });
    expect(screen.getByLabelText('Receiver')).toBeInTheDocument();
    expect(screen.getByLabelText('Satellite')).toBeInTheDocument();
    expect(screen.getByLabelText('Start')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: /filling the missing lines/u })).toBeChecked();
    expect(screen.queryByLabelText('shift_hz')).toBeNull();
    // The six tune parameters; recording the IQ is not counted while the reception does not start with the passes.
    expect(screen.getByText('6 more settings are shown in Advanced mode.')).toBeInTheDocument();
    expect(document.querySelector('.detail-setting-key')).toBeNull();
  });

  it('shows every group in the Advanced mode, Products before the stages, with the keys', async () => {
    await openSettings(parameterHarness('Stopped', catalogOptions(true), true));
    const groups = [...document.querySelectorAll('.detail-group-toggle')].map((toggle) => toggle.textContent);
    expect(groups).toEqual(['Reception', 'Products', 'Parameters of stage tune']);
    expect(screen.queryByText(/more settings? (is|are) shown in Advanced mode/u)).toBeNull();
    expect(screen.getByText('files.fill_missing')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Start'), { target: { value: 'passes' } });
    expect(screen.getByRole('switch', { name: /Record the IQ/u })).toBeInTheDocument();
    expect(screen.getByLabelText(/^Start before the rise/u)).toHaveValue('60');
  });

  it('edits every option of an instance (each key of an entry of pipelines.instances has a field)', async () => {
    const stored = {
      main: {
        plugin: 'catalog',
        pipeline: 'catalog-chain',
        source: { device: 'file:sn:one' },
        satellite: null,
        parameters: { tune: { decimation: 2 } },
        autostart: false,
        passGate: { startMarginSeconds: 30, stopMarginSeconds: 45, recordIq: false },
      },
    };
    const h = parameterHarness('Stopped', { ...catalogOptions(false), stored });
    await openSettings(h);
    const options = new Set([...document.querySelectorAll('[data-option]')].map((field) => field.getAttribute('data-option')));
    const fieldOf: Record<string, string> = {
      plugin: 'plugin',
      pipeline: 'pipeline',
      source: 'source',
      satellite: 'satellite',
      autostart: 'start',
      passGate: 'start',
      parameters: 'tune.decimation',
      'passGate.startMarginSeconds': 'passGate.startMarginSeconds',
      'passGate.stopMarginSeconds': 'passGate.stopMarginSeconds',
      'passGate.recordIq': 'passGate.recordIq',
    };
    const keys = [
      ...Object.keys(stored.main),
      ...Object.keys(stored.main.passGate).map((key) => `passGate.${key}`),
    ];
    for (const key of keys) expect(options.has(fieldOf[key] ?? key), key).toBe(true);
    expect(input('decimation')).toHaveValue('2');
    // The edits go back into the entry of this instance alone, through the configuration.
    fireEvent.change(screen.getByLabelText(/^Stop after the set/u), { target: { value: '90' } });
    fireEvent.change(input('decimation'), { target: { value: '3' } });
    await pressSave();
    fireEvent.click(screen.getByRole('button', { name: 'Save the change' }));
    await settle();
    await settle();
    expect(savedInstances(h)?.['main']).toEqual({
      ...stored.main,
      parameters: { tune: { decimation: 3 } },
      passGate: { startMarginSeconds: 30, stopMarginSeconds: 90 },
    });
  });
});

describe('the layout styles', () => {
  it.each(['list-detail', 'table-panel', 'item-page', 'levels'] as const)('draws the instances and their sections in the %s style', async (style) => {
    const h = parameterHarness('Running');
    await open(h, { style, path: '/pipeline-manager/main' });
    expect(screen.getAllByText('main').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: 'Stop' })).toBeEnabled();
    expect(screen.getAllByText(/catalog \/ catalog-chain/u).length).toBeGreaterThan(0);
    await open(h, { style, path: '/pipeline-manager/main/stages' });
    expect(screen.getAllByText('tune: Tuner 1.2.0').length).toBeGreaterThan(0);
  });

  it('keeps the address of an instance and its section', async () => {
    const h = parameterHarness('Stopped');
    const { router } = await open(h, { path: '/pipeline-manager/main/settings' });
    expect(router.state.location.pathname).toBe('/pipeline-manager/main/settings');
    expect(screen.getByRole('tab', { name: 'Settings', selected: true })).toBeInTheDocument();
  });
});

describe('removing and duplicating', () => {
  it('refuses to remove a running reception and says why', async () => {
    const h = parameterHarness('Running');
    await open(h);
    fireEvent.click(within(header()).getByRole('button', { name: 'Remove' }));
    await settle();
    expect(header()).toHaveTextContent('The reception main is running or starting.');
    expect(h.save).not.toHaveBeenCalled();
  });

  it('asks before removing a stopped reception and saves the others', async () => {
    const h = harness({ instances: [summary('main'), summary('other')] }, (name) => ({ ...richDetail('Stopped'), name }));
    await open(h);
    fireEvent.click(within(header()).getByRole('button', { name: 'Remove' }));
    await settle();
    fireEvent.click(within(screen.getByRole('dialog', { name: 'Remove this reception?' })).getByRole('button', { name: 'Remove' }));
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'Save the change' }));
    await settle();
    await settle();
    expect(Object.keys(savedInstances(h) ?? {})).toEqual(['other']);
  });

  it('duplicates a reception under a new name, not starting by itself', async () => {
    const h = harness({ instances: [{ ...summary('main'), autostart: true }] }, () => richDetail('Stopped'));
    await open(h);
    fireEvent.click(within(header()).getByRole('button', { name: 'Duplicate' }));
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'New reception' });
    expect(within(dialog).getByLabelText(/^Name/u)).toHaveValue('main-copy');
    expect(within(dialog).getByRole('switch', { name: /Start with the application/u })).not.toBeChecked();
  });
});

describe('language and accessibility', () => {
  it('is in Brazilian Portuguese', async () => {
    const h = harness();
    await open(h, { language: 'pt-BR' });
    const broken = rowOf('broken');
    expect(broken).toHaveTextContent('O pipeline não pôde ser construído a partir de sua definição.');
    expect(header()).toHaveTextContent('A definição desta instância não é válida. Verifique a configuração.');
    // The state name is never translated.
    expect(broken).toHaveTextContent('Error');
    await openInstance('main');
    expect(screen.getByRole('button', { name: 'Iniciar' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Histórico de estados' })).toBeInTheDocument();
    await openSection('Estágios');
    expect(screen.getAllByText(/ainda não construído/u).length).toBeGreaterThan(0);
  });

  it('has the same pipeline keys in both languages, including every reason and error', () => {
    const keys = (language: 'en' | 'pt-BR') =>
      [...CATALOGS[language].keys()].filter((key) => key.startsWith('pipelines.') || key.startsWith('errors.pipeline.')).sort();
    expect(keys('pt-BR')).toEqual(keys('en'));
    for (const reason of ['noInput', 'inputDrops', 'lockLost', 'dataErrors', 'sinkRefused', 'recovering', 'recoveryExhausted', 'stageUnresponsive', 'stageFailed', 'startFailed', 'stagesLost', 'notImplemented', 'unsupported', 'buildFailed']) {
      expect(CATALOGS.en.has(`pipelines.reason.${reason}`), reason).toBe(true);
    }
    for (const code of ['unknown_instance', 'instance_invalid', 'source_not_ready', 'source_in_use', 'restart_required', 'parameter_range', 'parameter_type', 'parameter_choice', 'parameter_text', 'unknown_parameter', 'unknown_stage', 'parameters_not_saved']) {
      expect(CATALOGS.en.has(`errors.pipeline.${code}`), code).toBe(true);
    }
  });

  it.each(['light', 'dark'] as const)('has no accessibility violation in the %s theme', async (theme) => {
    document.documentElement.dataset.theme = theme;
    const { container } = await open(harness());
    expect(await accessibilityViolations(container)).toEqual([]);
    delete document.documentElement.dataset.theme;
  });

  it.each(['light', 'dark'] as const)('has no accessibility violation with the settings open, in the %s theme', async (theme) => {
    document.documentElement.dataset.theme = theme;
    const { container } = await open(parameterHarness('Running', {}, true), { path: '/pipeline-manager/main/settings' });
    openGroups();
    expect(screen.getByLabelText('shift_hz')).toBeInTheDocument();
    expect(await accessibilityViolations(container)).toEqual([]);
    delete document.documentElement.dataset.theme;
  });

  it.each(['light', 'dark'] as const)('has no accessibility violation when empty, in the %s theme', async (theme) => {
    document.documentElement.dataset.theme = theme;
    const { container } = await open(harness({ instances: [] }));
    expect(await accessibilityViolations(container)).toEqual([]);
    delete document.documentElement.dataset.theme;
  });
});
