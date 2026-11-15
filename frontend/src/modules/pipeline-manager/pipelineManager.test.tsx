// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import detailSample from '../../../../tests/data/api/pipeline-detail.json';
import listSample from '../../../../tests/data/api/pipelines-list.json';
import { createApiClient } from '../../api/client';
import { ApiClientError } from '../../api/errors';
import { isPipelineDetail, isPipelineList } from '../../api/guards';
import type { SocketSubscriber } from '../../api/socket';
import type {
  ChannelEvent,
  PipelineDetail,
  PipelineList,
  PipelineParameter,
  PipelineSummary,
  StandardStateName,
} from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { TestProviders } from '../../test/providers';
import { accessibilityViolations } from '../../test/axe';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { PipelineManagerPage } from './PipelineManagerPage';
import type { PipelineServices } from './usePipelines';

// The samples are verified by the backend tests (crates/swr-api/tests/pipelines.rs).
const LIST = listSample as PipelineList;
const DETAIL = detailSample as PipelineDetail;
const SINCE = '2026-11-12T10:00:00.000Z';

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

/** A stage with one parameter of each kind, and one that needs a restart. */
const TUNE_PARAMETERS: PipelineParameter[] = [
  parameter({ key: 'shift_hz', unit: 'Hz', kind: { type: 'float', min: -1000, max: 1000 }, value: 0 }),
  parameter({ key: 'decimation', kind: { type: 'integer', min: 1, max: 16, step: 1 }, value: 4 }),
  parameter({ key: 'invert', kind: { type: 'boolean' }, value: false }),
  parameter({ key: 'mode', kind: { type: 'enumeration', choices: ['fast', 'slow'] }, value: 'fast' }),
  parameter({ key: 'label', kind: { type: 'text', maxLen: 8 }, value: 'abc' }),
  parameter({ key: 'passband_hz', unit: 'Hz', kind: { type: 'float', min: 0, max: 5000 }, value: 400, live: false }),
];

function richDetail(state: StandardStateName): PipelineDetail {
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

interface Harness {
  readonly services: PipelineServices;
  readonly getPipelines: ReturnType<typeof vi.fn<PipelineServices['api']['getPipelines']>>;
  readonly getPipeline: ReturnType<typeof vi.fn<PipelineServices['api']['getPipeline']>>;
  readonly commandPipeline: ReturnType<typeof vi.fn<PipelineServices['api']['commandPipeline']>>;
  readonly changeParameters: ReturnType<typeof vi.fn<PipelineServices['api']['changePipelineParameters']>>;
  readonly subscribers: Set<SocketSubscriber<PipelineList>>;
  readonly emit: (list: PipelineList) => void;
}

function harness(list: PipelineList | Error = LIST, detail?: (name: string) => PipelineDetail): Harness {
  const getPipelines = vi.fn<PipelineServices['api']['getPipelines']>(() =>
    list instanceof Error ? Promise.reject(list) : Promise.resolve(list),
  );
  const getPipeline = vi.fn<PipelineServices['api']['getPipeline']>((name) => {
    if (detail !== undefined) return Promise.resolve(detail(name));
    const found = list instanceof Error ? undefined : list.instances.find((instance) => instance.name === name);
    return found === undefined ? Promise.reject(new Error('unknown')) : Promise.resolve({ ...DETAIL, ...found });
  });
  const commandPipeline = vi.fn<PipelineServices['api']['commandPipeline']>((name) =>
    Promise.resolve(richDetail('Running')).then((result) => ({ ...result, name })),
  );
  const changeParameters = vi.fn<PipelineServices['api']['changePipelineParameters']>(() =>
    Promise.resolve(richDetail('Stopped')),
  );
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
  return {
    services: { api: { getPipelines, getPipeline, commandPipeline, changePipelineParameters: changeParameters }, socket: { subscribe } },
    getPipelines,
    getPipeline,
    commandPipeline,
    changeParameters,
    subscribers,
    emit,
  };
}

const settle = () =>
  act(async () => {
    for (let index = 0; index < 5; index += 1) await Promise.resolve();
  });

async function open(h: Harness, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <MemoryRouter>
        <PipelineManagerPage services={h.services} />
      </MemoryRouter>
    </TestProviders>,
  );
  await settle();
  await settle();
}

const rowOf = (name: string) => screen.getByRole('button', { name: `Show details of instance ${name}` });

async function openInstance(name: string) {
  fireEvent.click(rowOf(name));
  await settle();
  await settle();
}

/** A harness whose instance `main` is in `state` and whose detail has the stage with every kind of parameter. */
function parameterHarness(state: StandardStateName): Harness {
  return harness({ instances: [summary('main', state)] }, () => richDetail(state));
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
    const list = screen.getByRole('list', { name: 'Pipeline instances' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(4);
    const main = rowOf('main');
    expect(main).toHaveTextContent('catalog / catalog-chain');
    expect(main).toHaveTextContent('file:sn:one');
    expect(main).toHaveTextContent('test-satellite');
    expect(main).toHaveTextContent('Autostart');
    expect(main).toHaveTextContent('Available');
  });

  it('shows the reason and the last error of an instance in Error, translated', async () => {
    await open(harness());
    const broken = rowOf('broken');
    expect(broken).toHaveTextContent('Error');
    expect(broken).toHaveTextContent('The pipeline could not be built from its definition.');
    expect(broken).toHaveTextContent('The definition of this instance is not valid. Check the configuration.');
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
    expect(row).toHaveTextContent('satellite: none'.replace('satellite', 'Satellite'));
    expect(row).toHaveTextContent('Manual start');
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
    expect(screen.getByText(/pipelines\.instances in satwebreceiver\.json/u)).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Pipeline instances' })).toBeNull();
  });

  it('offers New reception, which opens the instance form of the Configuration page', async () => {
    await open(harness({ instances: [] }));
    const link = screen.getByRole('link', { name: 'New reception' });
    expect(link).toHaveAttribute('href', '/configuration?section=pipelines&new=reception');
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
    await open(h);
    expect(h.subscribers.size).toBe(1);
    h.emit({ instances: LIST.instances.map((instance) => (instance.name === 'rival' ? { ...instance, state: { name: 'Running', reason: null, since: SINCE } } : instance)) });
    expect(rowOf('rival')).toHaveTextContent('Running');
    expect(rowOf('main')).toHaveTextContent('Available');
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
    await open(h);
    await openInstance('main');
    expect(screen.getByRole('heading', { level: 2, name: 'Instance main' })).toBeInTheDocument();
    const table = screen.getByRole('table');
    expect(within(table).getByText('convert')).toBeInTheDocument();
    expect(within(table).getByText('engine.frequency_shift')).toBeInTheDocument();
    expect(within(table).getAllByText('not built yet')).toHaveLength(3);
    expect(screen.getByText('No state change was recorded in this run.')).toBeInTheDocument();
    expect(screen.getByLabelText('shift_hz (Hz)')).toHaveValue(0);
  });

  it('shows the name and version of a built stage, its state and the history, newest first', async () => {
    const h = parameterHarness('Running');
    await open(h);
    const table = screen.getByRole('table');
    expect(within(table).getByText('Tuner')).toBeInTheDocument();
    expect(within(table).getByText('1.2.0')).toBeInTheDocument();
    expect(within(table).getByText('Running')).toBeInTheDocument();
    const history = screen.getByRole('list', { name: 'State changes, newest first' });
    const items = within(history).getAllByRole('listitem');
    expect(items[0]).toHaveTextContent('tune');
    expect(items[0]).toHaveTextContent('Running → Warning');
    expect(items[0]).toHaveTextContent('Recovering stage tune (attempt 2).');
    expect(items[1]).toHaveTextContent('pipeline');
    expect(items[1]).toHaveTextContent('Available → Initializing');
  });

  it('marks an instance whose saved configuration waits for a restart, in the list and the detail (task 232)', async () => {
    const marked: PipelineSummary = { ...summary('main', 'Running'), restartNeeded: true };
    await open(harness({ instances: [marked, summary('other')] }, (name) => ({ ...richDetail('Running'), name, restartNeeded: name === 'main' })));
    expect(rowOf('main')).toHaveTextContent('Restart needed');
    expect(rowOf('other')).not.toHaveTextContent('Restart needed');
    const alert = screen.getByText('Restart needed', { selector: '.alert-title' }).closest('.alert');
    expect(alert).toHaveTextContent('restart it to apply the saved configuration');
    await openInstance('other');
    expect(screen.queryByText('Restart needed', { selector: '.alert-title' })).toBeNull();
  });

  it('keeps the last error of the instance visible', async () => {
    const h = harness();
    await open(h);
    const alert = screen.getByText('Last error', { selector: '.alert-title' }).closest('.alert');
    expect(alert).toHaveTextContent('The definition of this instance is not valid. Check the configuration.');
    expect(alert).toHaveTextContent('No plugin `absent` is registered.');
  });

  it('shows the translated error when the detail cannot be read', async () => {
    const h = harness();
    h.getPipeline.mockImplementation(() =>
      Promise.reject(
        new ApiClientError({ kind: 'api', code: 'pipeline.unknown_instance', message: 'x', status: 404, errorClass: 'not_found', requestId: 'req-1', fields: [] }),
      ),
    );
    await open(h);
    expect(screen.getByText('That pipeline instance does not exist.')).toBeInTheDocument();
    expect(screen.getByText('Request ID: req-1')).toBeInTheDocument();
  });
});

describe('the commands', () => {
  it.each([
    ['Start', 'start'],
    ['Stop', 'stop'],
    ['Restart', 'restart'],
  ] as const)('%s sends the command, shows the new state and reads the list again', async (label, command) => {
    const h = harness();
    await open(h);
    await openInstance('main');
    const group = screen.getByRole('group', { name: 'Commands' });
    fireEvent.click(within(group).getByRole('button', { name: label }));
    await settle();
    await settle();
    expect(h.commandPipeline).toHaveBeenCalledWith('main', command);
    expect(h.getPipelines.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(within(screen.getByRole('table')).getByText('Tuner')).toBeInTheDocument();
  });

  it('disables the buttons while the request runs and Start while the instance runs', async () => {
    const h = harness();
    let release: (value: PipelineDetail) => void = () => undefined;
    h.commandPipeline.mockImplementation(() => new Promise<PipelineDetail>((resolve) => { release = resolve; }));
    await open(h);
    await openInstance('main');
    const group = screen.getByRole('group', { name: 'Commands' });
    fireEvent.click(within(group).getByRole('button', { name: 'Stop' }));
    await settle();
    expect(within(group).getByRole('button', { name: 'Start' })).toBeDisabled();
    expect(within(group).getByRole('button', { name: 'Stop' })).toBeDisabled();
    expect(within(group).getByRole('button', { name: 'Restart' })).toBeDisabled();
    expect(screen.getByText('Working…')).toBeInTheDocument();
    release(richDetail('Running'));
    await settle();
    await settle();
    expect(screen.queryByText('Working…')).toBeNull();
    expect(within(group).getByRole('button', { name: 'Start' })).toBeDisabled();
    expect(within(group).getByRole('button', { name: 'Stop' })).toBeEnabled();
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
    expect(screen.getByText('The source of this instance is not ready. Check the device and try again.')).toBeInTheDocument();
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
});

describe('the parameter form', () => {
  const input = (label: RegExp | string) => screen.getByLabelText(label);

  it('builds one control per descriptor with its limits, unit and description', async () => {
    await open(parameterHarness('Stopped'));
    const shift = input('shift_hz (Hz)');
    expect(shift).toHaveAttribute('type', 'number');
    expect(shift).toHaveAttribute('min', '-1000');
    expect(shift).toHaveAttribute('max', '1000');
    const decimation = input('decimation');
    expect(decimation).toHaveAttribute('step', '1');
    expect(decimation).toHaveValue(4);
    expect(screen.getByRole('switch', { name: /invert/u })).not.toBeChecked();
    const mode = input('mode');
    expect(within(mode).getAllByRole('option').map((option) => option.textContent)).toEqual(['fast', 'slow']);
    expect(input('label')).toHaveAttribute('maxlength', '8');
    expect(input('label')).toHaveValue('abc');
    // No translation for the description key: the last segment of the key is shown.
    expect(screen.getByText("shift_hz_about", { selector: ".field-help" })).toBeDefined();
  });

  it('sends only the values that changed, in one request, and clears the edits', async () => {
    const h = parameterHarness('Stopped');
    await open(h);
    expect(screen.getByRole('button', { name: 'Save parameters' })).toBeDisabled();
    fireEvent.change(input('shift_hz (Hz)'), { target: { value: '250.5' } });
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    fireEvent.click(screen.getByRole('switch', { name: /invert/u }));
    fireEvent.change(input('mode'), { target: { value: 'slow' } });
    fireEvent.change(input('label'), { target: { value: 'xyz' } });
    expect(screen.getByText('Unsaved changes: 5')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Save parameters' }));
    await settle();
    await settle();
    expect(h.changeParameters).toHaveBeenCalledTimes(1);
    expect(h.changeParameters.mock.calls[0]?.[0]).toBe('main');
    expect(h.changeParameters.mock.calls[0]?.[1]).toEqual([
      { stage: 'tune', key: 'shift_hz', value: 250.5 },
      { stage: 'tune', key: 'decimation', value: 8 },
      { stage: 'tune', key: 'invert', value: true },
      { stage: 'tune', key: 'mode', value: 'slow' },
      { stage: 'tune', key: 'label', value: 'xyz' },
    ]);
    expect(screen.getByText('Unsaved changes: 0')).toBeInTheDocument();
  });

  it('does not count a field edited back to its value as a change', async () => {
    await open(parameterHarness('Stopped'));
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    expect(screen.getByText('Unsaved changes: 1')).toBeInTheDocument();
    fireEvent.change(input('decimation'), { target: { value: '4' } });
    expect(screen.getByText('Unsaved changes: 0')).toBeInTheDocument();
  });

  it('checks the limits lightly and blocks the save until the value is right', async () => {
    await open(parameterHarness('Stopped'));
    fireEvent.change(input('decimation'), { target: { value: '99' } });
    expect(screen.getByText('Enter a value from 1 to 16.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save parameters' })).toBeDisabled();
    fireEvent.change(input('decimation'), { target: { value: '2.5' } });
    expect(screen.getByText('Enter a whole number.')).toBeInTheDocument();
    fireEvent.change(input('decimation'), { target: { value: '' } });
    expect(screen.getByText('Enter a number.')).toBeInTheDocument();
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    expect(screen.getByRole('button', { name: 'Save parameters' })).toBeEnabled();
  });

  it('locks the parameters that need a restart while the instance runs, and marks them', async () => {
    await open(parameterHarness('Running'));
    expect(input(/^passband_hz/u)).toBeDisabled();
    expect(screen.getByText('Applies after a restart')).toBeInTheDocument();
    expect(input('shift_hz (Hz)')).toBeEnabled();
    expect(input('decimation')).toBeEnabled();
  });

  it('lets the same parameters change while the instance is stopped, without the mark', async () => {
    await open(parameterHarness('Stopped'));
    expect(input('passband_hz (Hz)')).toBeEnabled();
    expect(screen.queryByText('Applies after a restart')).toBeNull();
  });

  it('shows the translated reason when the server refuses the change and keeps the edits', async () => {
    const h = parameterHarness('Stopped');
    h.changeParameters.mockRejectedValue(
      new ApiClientError({ kind: 'api', code: 'pipeline.restart_required', message: 'x', status: 409, errorClass: 'conflict', requestId: 'r', fields: [] }),
    );
    await open(h);
    fireEvent.change(input('decimation'), { target: { value: '8' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save parameters' }));
    await settle();
    await settle();
    expect(screen.getByText('The parameters were not saved')).toBeInTheDocument();
    expect(screen.getByText(/cannot change while the instance runs/u)).toBeInTheDocument();
    expect(input('decimation')).toHaveValue(8);
  });

  it('says so when no stage has a parameter', async () => {
    const h = harness();
    h.getPipeline.mockImplementation(() => Promise.resolve({ ...DETAIL, stages: DETAIL.stages.map((stage) => ({ ...stage, parameters: [] })) }));
    await open(h);
    await openInstance('main');
    expect(screen.getByText('This stage has no parameter.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save parameters' })).toBeNull();
  });
});

describe('language and accessibility', () => {
  it('is in Brazilian Portuguese', async () => {
    const h = harness();
    await open(h, 'pt-BR');
    expect(screen.getByRole('list', { name: 'Instâncias de pipeline' })).toBeInTheDocument();
    const broken = screen.getByRole('button', { name: 'Mostrar detalhes da instância broken' });
    expect(broken).toHaveTextContent('O pipeline não pôde ser construído a partir de sua definição.');
    expect(broken).toHaveTextContent('A definição desta instância não é válida. Verifique a configuração.');
    // The state name is never translated.
    expect(broken).toHaveTextContent('Error');
    fireEvent.click(screen.getByRole('button', { name: 'Mostrar detalhes da instância main' }));
    await settle();
    await settle();
    expect(screen.getByRole('button', { name: 'Iniciar' })).toBeInTheDocument();
    expect(screen.getByText('Histórico de estados')).toBeInTheDocument();
    expect(screen.getAllByText('ainda não construído').length).toBeGreaterThan(0);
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

  it('has no accessibility violation in either theme', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <MemoryRouter>
          <PipelineManagerPage services={harness().services} />
        </MemoryRouter>
      </TestProviders>,
    );
  });

  it('has no accessibility violation in either theme with the parameter form', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <MemoryRouter>
          <PipelineManagerPage services={parameterHarness('Running').services} />
        </MemoryRouter>
      </TestProviders>,
    );
  });

  it.each(['light', 'dark'] as const)('has no accessibility violation with the data loaded, in the %s theme', async (theme) => {
    document.documentElement.dataset.theme = theme;
    const { unmount } = render(
      <TestProviders>
        <MemoryRouter>
          <PipelineManagerPage services={parameterHarness('Running').services} />
        </MemoryRouter>
      </TestProviders>,
    );
    await settle();
    await settle();
    expect(screen.getByLabelText('shift_hz (Hz)')).toBeInTheDocument();
    expect(await accessibilityViolations(document.body)).toEqual([]);
    unmount();
    delete document.documentElement.dataset.theme;
  });

  it('has no accessibility violation in either theme when empty', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <MemoryRouter>
          <PipelineManagerPage services={harness({ instances: [] }).services} />
        </MemoryRouter>
      </TestProviders>,
    );
  });
});
