// SPDX-License-Identifier: GPL-3.0-or-later

import { act, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../../api/errors';
import { expectAccessibleInBothThemesOf, measurement, renderWidget, snapshot, transport } from './historyTesting';
import NumberCardWidget from './NumberCardWidget';

vi.mock('uplot', () => ({ default: vi.fn() }));

const card = (series: string) => <NumberCardWidget id="w" options={{ series }} deviceClass="pc" editing={false} />;

describe('the number card', () => {
  it('shows the live value with its unit, the sparkline and the increase of a counter in the range', async () => {
    const mocked = transport({
      data: { 'pipeline.packets_received': { values: [10, 40, 90, 124], change: 114 } },
      snapshot: snapshot([measurement('pipeline.packets_received', 124)]),
    });
    renderWidget(card('pipeline.packets_received'), mocked);
    expect(await screen.findByText('124')).toBeInTheDocument();
    expect(await screen.findByText('+114 in 6 h')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Packets received over 6 h/ })).toBeInTheDocument();
    // One request for the page, with the previous period (for the delta) and 360 points.
    expect(mocked.queries).toHaveLength(1);
    expect(mocked.queries[0]).toMatchObject({ names: ['pipeline.packets_received'], range: '6h', compare: true });
  });

  it('shows the change of a gauge from the start of the range, in the colour of better or worse only where that is known', async () => {
    const mocked = transport({
      data: { 'pipeline.mer_db': { values: [8, 9, 10], change: 2 } },
      snapshot: snapshot([measurement('pipeline.mer_db', 10, 'dB')]),
    });
    const { container } = renderWidget(card('pipeline.mer_db'), mocked);
    expect(await screen.findByText('Up')).toBeInTheDocument();
    expect(container.querySelector('.ncard-number')).toHaveTextContent('10 dB');
    expect(container.querySelector('.ncard-delta')).toHaveTextContent('2 in 6 h');
    expect(container.querySelector('.ncard-delta')).toHaveAttribute('data-tone', 'good');
  });

  it('colours the card only where the monitor defines a threshold, and says it in words', async () => {
    const warm = transport({
      data: { 'cpu.usage_percent': { values: [60, 85, 85] } },
      snapshot: snapshot([measurement('cpu.usage_percent', 85, 'percent', { warning: 80, error: 90 })]),
    });
    const { container, unmount } = renderWidget(card('cpu.usage_percent'), warm);
    expect(await screen.findByText('Warning')).toBeInTheDocument();
    expect(container.querySelector('.ncard')).toHaveAttribute('data-state', 'warning');
    unmount();
    const free = transport({ data: { 'pipeline.mer_db': { values: [1, 2, 3] } }, snapshot: snapshot([measurement('pipeline.mer_db', 3, 'dB')]) });
    const view = renderWidget(card('pipeline.mer_db'), free);
    await screen.findByText('dB');
    expect(view.container.querySelector('.ncard')).toHaveAttribute('data-state', 'none');
    expect(screen.queryByText('Warning')).toBeNull();
  });

  it('follows the live snapshot', async () => {
    const mocked = transport({ data: { 'pipeline.mer_db': { values: [8, 9] } }, snapshot: snapshot([measurement('pipeline.mer_db', 9, 'dB')]) });
    const { container } = renderWidget(card('pipeline.mer_db'), mocked);
    await screen.findByText('dB');
    expect(container.querySelector('.ncard-number')).toHaveTextContent('9 dB');
    act(() => {
      mocked.push(snapshot([measurement('pipeline.mer_db', 11.5, 'dB')], 2));
    });
    await waitFor(() => {
      expect(container.querySelector('.ncard-number')).toHaveTextContent('11.5 dB');
    });
  });

  it('says so, and draws no line, for a measurement without history', async () => {
    const mocked = transport({ data: { 'pipeline.mer_db': { values: [null, null] } }, snapshot: snapshot([]) });
    renderWidget(card('pipeline.mer_db'), mocked);
    expect(await screen.findByText('No history yet.')).toBeInTheDocument();
    expect(screen.queryByRole('img')).toBeNull();
  });

  it('says that the station keeps no history of a measurement it does not know', async () => {
    renderWidget(card('nothing.here'), transport());
    expect(await screen.findByText('The station keeps no history of this measurement.')).toBeInTheDocument();
  });

  it('shows the standard Not Implemented state when the station has no history store', async () => {
    const error = new ApiClientError({ kind: 'api', code: 'api.not_implemented', message: 'no', status: 501 });
    renderWidget(card('pipeline.mer_db'), transport({ list: error }));
    expect(await screen.findByText('This widget is not available in this version yet.')).toBeInTheDocument();
  });

  it('draws a gap in a sparkline as a gap', async () => {
    const mocked = transport({ data: { 'pipeline.mer_db': { values: [1, 2, null, 3, 4] } }, snapshot: snapshot([measurement('pipeline.mer_db', 4, 'dB')]) });
    const { container } = renderWidget(card('pipeline.mer_db'), mocked);
    await screen.findByRole('img');
    expect(container.querySelectorAll('.sparkline-line')).toHaveLength(2);
  });

  it('is accessible in both themes', async () => {
    const mocked = transport({ data: { 'pipeline.mer_db': { values: [8, 9, 10] } }, snapshot: snapshot([measurement('pipeline.mer_db', 10, 'dB')]) });
    const { container } = renderWidget(card('pipeline.mer_db'), mocked);
    await screen.findByRole('img');
    await expectAccessibleInBothThemesOf(container);
  });
});
