// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';

import type { Measurement, PipelineSummary, StandardStateName } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { TestProviders } from '../../test/providers';
import { ProcessingBlock, type ProcessingServices } from './ProcessingBlock';

const SINCE = '2026-11-12T10:00:00.000Z';

function instance(name: string, state: StandardStateName, satellite: string | null = 'GOES-16'): PipelineSummary {
  return {
    name,
    plugin: 'goes-hrit',
    pipeline: 'hrit',
    source: 'device:sdr0',
    satellite,
    autostart: false,
    state: { name: state, reason: null, since: SINCE },
    lastError: null,
  };
}

function m(name: string, unit: string, value: number | null, extra: Partial<Measurement> = {}): Measurement {
  return {
    name,
    unit,
    value,
    provenance: value === null ? 'unavailable' : 'measured',
    sampledAt: SINCE,
    thresholds: null,
    ...extra,
  };
}

function services(instances: PipelineSummary[], measurements: Measurement[]): ProcessingServices {
  return {
    pipelines: {
      api: {
        getPipelines: () => Promise.resolve({ instances }),
        getPipeline: () => Promise.reject(new Error('unused')),
        commandPipeline: () => Promise.reject(new Error('unused')),
        changePipelineParameters: () => Promise.reject(new Error('unused')),
      },
      socket: { subscribe: () => () => undefined },
    },
    monitor: {
      api: {
        getMonitorSnapshot: () =>
          Promise.resolve({ sequence: 1, time: SINCE, degradationLevel: 'normal', measurements }),
      },
      socket: { subscribeMonitor: () => () => undefined },
    },
  };
}

async function show(s: ProcessingServices, language?: 'en' | 'pt-BR') {
  await act(async () => {
    render(
      <TestProviders language={language}>
        <MemoryRouter>
          <ProcessingBlock services={s} />
        </MemoryRouter>
      </TestProviders>,
    );
    await Promise.resolve();
    await Promise.resolve();
  });
}

const tile = (label: string) => {
  const element = screen.getByText(label).closest('.stat');
  if (!(element instanceof HTMLElement)) throw new Error(`No tile ${label}`);
  return element;
};

const RUNNING = [
  m('pipeline.running', 'pipelines', 1),
  m('pipeline.input_samples_per_second', 'samples/s', 1_000_000),
  m('pipeline.packets_received', 'packets', 120),
  m('pipeline.packets_lost', 'packets', 3),
  m('pipeline.decoding_errors', 'errors', null),
  m('pipeline.viterbi_ber', 'ratio', 0.07, { thresholds: { warning: 0.05, error: 0.2 } }),
];

describe('Processing block', () => {
  it('says so, with a link, when no instance exists', async () => {
    await show(services([], []));
    expect(screen.getByText(/No pipeline instance is configured/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the Pipeline Manager' })).toHaveAttribute('href', '/pipeline-manager');
  });

  it('shows the real counters of a running pipeline, "—" for the absent ones, and declared metrics generically', async () => {
    await show(services([instance('main', 'Running')], RUNNING));
    expect(tile('Satellite')).toHaveTextContent('GOES-16');
    expect(tile('Pipeline')).toHaveTextContent('goes-hrit / hrit');
    expect(tile('State')).toHaveTextContent('Running');
    expect(tile('Packets received')).toHaveTextContent('120');
    expect(tile('Packets lost')).toHaveTextContent('3');
    expect(within(tile('Decoding errors')).getByRole('img', { name: 'No value available' })).toBeInTheDocument();
    expect(tile('viterbi ber')).toHaveTextContent('0.07');
    expect(screen.getByRole('link', { name: 'Quality history' })).toHaveAttribute('href', '/reception-quality');
  });

  it('does not show the spacecraft identifier, which GOES HRIT always sends as 0', async () => {
    await show(services([instance('main', 'Running')], [...RUNNING, m('pipeline.spacecraft_id', 'id', 0)]));
    expect(screen.queryByText('Spacecraft id')).not.toBeInTheDocument();
  });

  it('shows the time of the last reception once a product was stored, and "—" before', async () => {
    const last: Measurement = { ...m('pipeline.last_reception', 'text', null), value: '2026-11-13T12:00:00Z', provenance: 'measured' };
    await show(services([instance('main', 'Running')], [...RUNNING, last]));
    expect(tile('Last reception')).toHaveTextContent('2026-11-13T12:00:00Z');
    expect(tile('Images received')).toHaveTextContent('—');
  });

  it('shows no last reception that no source provides', async () => {
    await show(services([instance('main', 'Running')], RUNNING));
    expect(tile('Last reception')).toHaveTextContent('—');
  });

  it('shows what was not stored on purpose as one informative tile, never as a failure', async () => {
    await show(
      services(
        [instance('main', 'Running')],
        [
          ...RUNNING,
          m('pipeline.products_skipped.emwin', 'products', 912),
          m('pipeline.products_skipped.dcs', 'files', 613),
          m('pipeline.products_skipped.text', 'files', 0),
          m('pipeline.products_skipped.unknown', 'files', null),
          m('pipeline.products_skipped.original_images', 'files', 196),
          m('pipeline.vcdus_skipped', 'frames', 19_235),
        ],
      ),
    );
    const notStored = tile('Not stored (images only)');
    expect(notStored).toHaveTextContent('1721');
    expect(within(notStored).getByTitle(/Not a failure/)).toBeInTheDocument();
    expect(tile('Frames not reassembled (images only)')).toHaveTextContent('19,235');
    // Not repeated as raw counters.
    expect(screen.queryByText('products skipped.emwin')).toBeNull();
    expect(screen.queryByText('vcdus skipped')).toBeNull();
  });

  it('shows the incomplete images discarded by choice, with its sentence, apart from the other counters (task 256)', async () => {
    await show(
      services([instance('main', 'Running')], [...RUNNING, m('pipeline.images_discarded_incomplete', 'images', 4)]),
    );
    const discarded = tile('Incomplete images discarded');
    expect(discarded).toHaveTextContent('4');
    expect(within(discarded).getByTitle(/Not a failure and not a loss/)).toBeInTheDocument();
    // Not repeated as a raw counter.
    expect(screen.queryByText('images discarded incomplete')).toBeNull();
  });

  it('shows no discarded-images tile while the value is unavailable', async () => {
    await show(
      services([instance('main', 'Running')], [...RUNNING, m('pipeline.images_discarded_incomplete', 'images', null)]),
    );
    expect(screen.queryByText('Incomplete images discarded')).toBeNull();
    expect(screen.queryByText('images discarded incomplete')).toBeNull();
  });

  it('shows no not-stored tile when the plugin declares no such counter', async () => {
    await show(services([instance('main', 'Running')], RUNNING));
    expect(screen.queryByText('Not stored (images only)')).toBeNull();
  });

  it('shows a stopped instance without invented values', async () => {
    await show(services([instance('main', 'Stopped', null)], []));
    expect(tile('State')).toHaveTextContent('Stopped');
    expect(tile('Satellite')).toHaveTextContent('—');
    expect(tile('Packets received')).toHaveTextContent('—');
  });

  it('shows the Error state of an instance', async () => {
    await show(services([instance('main', 'Error')], []));
    expect(tile('State')).toHaveTextContent('Error');
  });

  it('selects among several instances and warns that the counters add up', async () => {
    await show(services([instance('a', 'Running'), instance('b', 'Stopped', 'NOAA 19')], RUNNING));
    expect(screen.getByText(/add up every pipeline/)).toBeInTheDocument();
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'b' } });
    expect(tile('Satellite')).toHaveTextContent('NOAA 19');
    expect(tile('State')).toHaveTextContent('Stopped');
  });

  it('is in Brazilian Portuguese', async () => {
    await show(services([instance('main', 'Running')], RUNNING), 'pt-BR');
    expect(tile('Satélite')).toHaveTextContent('GOES-16');
    expect(tile('Pacotes recebidos')).toHaveTextContent('120');
  });

  it('has Portuguese texts for every new key', () => {
    for (const key of CATALOGS.en.keys()) {
      if (key.startsWith('dashboard.processing')) expect(CATALOGS['pt-BR'].has(key), key).toBe(true);
    }
  });
});
