// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import detailSample from '../../../../tests/data/api/plugin-detail.json';
import listSample from '../../../../tests/data/api/plugins-list.json';
import { ApiClientError } from '../../api/errors';
import { isPluginDetail, isPluginList } from '../../api/guards';
import type { PluginDetail, PluginList, PluginStateName, PluginSummary } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { type PluginApi, PluginManagerPage } from './PluginManagerPage';

// The samples are verified by the backend tests (crates/swr-api/tests/plugins.rs); they describe
// the test-only plugin of the conformance kit, never a real one.
const LIST = listSample as PluginList;
const DETAIL = detailSample as PluginDetail;

function detailOf(summary: PluginSummary): PluginDetail {
  return { ...DETAIL, ...summary, metadata: summary.reasons.length === 0 ? DETAIL.metadata : null };
}

interface Harness {
  readonly api: PluginApi;
  readonly load: ReturnType<typeof vi.fn<PluginApi['getPlugins']>>;
  readonly detail: ReturnType<typeof vi.fn<PluginApi['getPlugin']>>;
}

function harness(list: PluginList | Error = LIST): Harness {
  const load = vi.fn<PluginApi['getPlugins']>(() =>
    list instanceof Error ? Promise.reject(list) : Promise.resolve(list),
  );
  const detail = vi.fn<PluginApi['getPlugin']>((id) => {
    const summary = list instanceof Error ? undefined : list.plugins.find((plugin) => plugin.id === id);
    return summary === undefined ? Promise.reject(new Error('unknown')) : Promise.resolve(detailOf(summary));
  });
  return { api: { getPlugins: load, getPlugin: detail }, load, detail };
}

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });

async function open(h: Harness, language?: 'pt-BR') {
  render(
    <TestProviders language={language}>
      <PluginManagerPage api={h.api} />
    </TestProviders>,
  );
  await settle();
  await settle();
}

function withState(state: PluginStateName): PluginList {
  const [first] = LIST.plugins;
  if (first === undefined) throw new Error('the sample has a plugin');
  const reasons =
    state === 'unsupported'
      ? [{ code: 'plugin.unsupported_platform', field: 'hardwareRequirements', message: 'does not run on linux-arm64' }]
      : [];
  return { ...LIST, plugins: [{ ...first, state, reasons }] };
}

describe('the plugin samples', () => {
  it('are accepted by the guards and refused when a field is wrong', () => {
    expect(isPluginList(LIST)).toBe(true);
    expect(isPluginDetail(DETAIL)).toBe(true);
    expect(isPluginList({ ...LIST, plugins: [{ ...LIST.plugins[0], state: 'stopped' }] })).toBe(false);
    expect(isPluginList({ ...LIST, contract: 1 })).toBe(false);
    expect(isPluginDetail({ ...DETAIL, metadata: { ...DETAIL.metadata, capabilities: 'all' } })).toBe(false);
    expect(isPluginDetail({ ...DETAIL, metadata: null })).toBe(true);
    const withoutMetadata: Record<string, unknown> = { ...DETAIL };
    delete withoutMetadata['metadata'];
    expect(isPluginDetail(withoutMetadata)).toBe(false);
  });
});

describe('the Plugin Manager screen', () => {
  it('lists every registered plugin with its protocol, version and state', async () => {
    await open(harness());
    expect(screen.getByRole('heading', { level: 1, name: 'Plugin Manager' })).toBeInTheDocument();
    const list = screen.getByRole('list', { name: 'Registered plugins' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(3);
    const alpha = within(list).getAllByRole('button', { name: 'Show details of Test plugin' })[0];
    expect(alpha).toHaveTextContent('test-protocol');
    expect(alpha).toHaveTextContent('0.1.0');
    expect(alpha).toHaveTextContent('Available');
    expect(within(list).getByText('Running')).toBeInTheDocument();
    expect(screen.getByText('Plugin contract 1.0')).toBeInTheDocument();
  });

  it('shows a refused plugin with the Error state and the reason that names the field', async () => {
    await open(harness());
    const list = screen.getByRole('list', { name: 'Registered plugins' });
    const broken = within(list).getAllByRole('button')[2];
    if (broken === undefined) throw new Error('three plugins');
    expect(broken).toHaveTextContent('Error');
    expect(broken).toHaveTextContent('A mandatory field is missing.');
    expect(broken).toHaveTextContent('protocol not declared');
    fireEvent.click(broken);
    await settle();
    await settle();
    expect(screen.getByText('field outputFormats')).toBeInTheDocument();
    expect(screen.getByText('the mandatory field `outputFormats` is missing')).toBeInTheDocument();
    expect(screen.getByText(/The metadata of this plugin was refused/u)).toBeInTheDocument();
  });

  it('shows the reasons in the list for a plugin without an identifier', async () => {
    await open(
      harness({
        ...LIST,
        plugins: [
          {
            position: 0,
            id: null,
            name: null,
            protocol: null,
            version: null,
            state: 'error',
            reasons: [{ code: 'plugin.missing_field', field: 'id', message: 'the mandatory field `id` is missing' }],
          },
        ],
      }),
    );
    expect(screen.getByText('Plugin without a name')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Show details/u })).toBeNull();
    expect(screen.getByText('field id')).toBeInTheDocument();
  });

  it('shows the detail with all fields, the declared parameters and the declared pipelines', async () => {
    const h = harness();
    await open(h);
    expect(h.detail).toHaveBeenCalledWith('alpha', expect.anything());
    expect(screen.getByText('Test-only plugin; never registered by the application.')).toBeInTheDocument();
    for (const label of [
      'Version',
      'Protocol',
      'Supported satellites',
      'Capabilities',
      'Output formats',
      'Hardware requirements',
      'Dependencies',
      'Compatibility',
    ]) {
      expect(screen.getByText(label)).toBeInTheDocument();
    }
    expect(screen.getByText('test-satellite')).toBeInTheDocument();
    expect(screen.getByText('decode-frames')).toBeInTheDocument();
    expect(screen.getByText('test-file')).toBeInTheDocument();
    expect(screen.getByText('Sample rate of at least 2 MS/s')).toBeInTheDocument();
    expect(screen.getByText('Bandwidth of at least 1.2 MHz')).toBeInTheDocument();
    expect(screen.getByText('Any supported platform')).toBeInTheDocument();
    expect(screen.getByText('No other plugin needed')).toBeInTheDocument();
    expect(screen.getByText('Not validated on any platform yet')).toBeInTheDocument();
    expect(screen.getByText('plugin 1.0 · pipeline 1 · stage 1.5')).toBeInTheDocument();
    const table = screen.getByRole('table');
    expect(within(table).getByText('symbol_rate')).toBeInTheDocument();
    expect(within(table).getByText('Number from 1,000 to 1,000,000')).toBeInTheDocument();
    expect(within(table).getByText('Bd')).toBeInTheDocument();
    expect(within(table).getByText('927,000')).toBeInTheDocument();
    expect(within(table).getByText('Needs a restart')).toBeInTheDocument();
    const pipeline = screen.getByRole('region', { name: 'Pipeline Test chain' });
    expect(within(pipeline).getByText('alpha-chain')).toBeInTheDocument();
    expect(within(pipeline).getByText('test.convert')).toBeInTheDocument();
    expect(within(pipeline).getByText('capacity: decode class')).toBeInTheDocument();
  });

  it.each([
    ['available', 'Available'],
    ['running', 'Running'],
    ['unsupported', 'Unsupported'],
  ] as const)('shows the %s state as text', async (state, text) => {
    await open(harness(withState(state)));
    const list = screen.getByRole('list', { name: 'Registered plugins' });
    expect(within(list).getByText(text)).toBeInTheDocument();
  });

  it('says honestly that no plugin is included and lists nothing', async () => {
    await open(harness({ contract: '1.0', plugins: [] }));
    expect(screen.getByText('No plugins are included in this version')).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Registered plugins' })).toBeNull();
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('shows an error block with a retry when the list cannot be read', async () => {
    const h = harness(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'x', status: null }));
    await open(h);
    expect(document.querySelector('.alert.error')).not.toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(h.load).toHaveBeenCalledTimes(2);
  });

  it('shows the translated error when the detail cannot be read', async () => {
    const h = harness();
    h.detail.mockImplementation(() =>
      Promise.reject(
        new ApiClientError({
          kind: 'api',
          code: 'plugin.unknown_plugin',
          message: 'No plugin is registered with the requested identifier.',
          status: 404,
          errorClass: 'not_found',
          requestId: 'req-3',
          fields: [],
        }),
      ),
    );
    await open(h);
    expect(screen.getByText('That plugin does not exist.')).toBeInTheDocument();
  });

  it('is in Brazilian Portuguese', async () => {
    await open(harness(), 'pt-BR');
    expect(screen.getByRole('list', { name: 'Plugins registrados' })).toBeInTheDocument();
    expect(screen.getByText('Falta um campo obrigatório.')).toBeInTheDocument();
    expect(screen.getByText('Requisitos de hardware')).toBeInTheDocument();
    expect(screen.getByText('Exige reinício')).toBeInTheDocument();
    // The state name is never translated.
    expect(screen.getAllByText('Available').length).toBeGreaterThan(0);
  });

  it('has the same plugin keys in both languages', () => {
    const keys = (language: 'en' | 'pt-BR') =>
      [...CATALOGS[language].keys()].filter((key) => key.startsWith('plugins.') || key.startsWith('errors.plugin.')).sort();
    expect(keys('pt-BR')).toEqual(keys('en'));
    expect(keys('en').length).toBeGreaterThan(50);
  });

  it('has no accessibility violation in either theme', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <PluginManagerPage api={harness().api} />
      </TestProviders>,
    );
  });

  it('has no accessibility violation in either theme when empty', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <PluginManagerPage api={harness({ contract: '1.0', plugins: [] }).api} />
      </TestProviders>,
    );
  });
});
