// SPDX-License-Identifier: GPL-3.0-or-later

import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import GaugeWidget, { niceCeil, scaleOf } from './GaugeWidget';
import { expectAccessibleInBothThemesOf, info, measurement, renderWidget, seriesOf, snapshot, transport } from './historyTesting';

vi.mock('uplot', () => ({ default: vi.fn() }));

const gauge = (series: string) => <GaugeWidget id="g" options={{ series }} deviceClass="pc" editing={false} />;

describe('scaleOf', () => {
  it('is 0 to 100 for a percentage', () => {
    expect(scaleOf(info('a', 'percent'), undefined, 40)).toEqual([0, 100]);
  });
  it('runs a little past the highest threshold', () => {
    expect(scaleOf(info('a', 'celsius', 'gauge', { warning: 70, error: 80 }), undefined, 50)).toEqual([0, 100]);
  });
  it('uses the largest value of the range when there is no threshold', () => {
    const answer = seriesOf('a', 'dB', 'gauge', { values: [2, 9] });
    expect(scaleOf(info('a', 'dB'), answer, 9)).toEqual([0, 10]);
  });
  it('has no scale when nothing says one', () => {
    expect(scaleOf(info('a', 'dB'), undefined, null)).toBeNull();
  });
  it('rounds up to a round number', () => {
    expect([niceCeil(0.7), niceCeil(8), niceCeil(23), niceCeil(260)]).toEqual([1, 10, 25, 500]);
  });
});

describe('the gauge', () => {
  it('is a meter with the value, the scale and the thresholds', async () => {
    const mocked = transport({
      data: { 'cpu.usage_percent': { values: [40, 95] } },
      snapshot: snapshot([measurement('cpu.usage_percent', 95, 'percent', { warning: 80, error: 90 })]),
    });
    const { container } = renderWidget(gauge('cpu.usage_percent'), mocked);
    const meter = await screen.findByRole('meter', { name: 'Processor use' });
    expect(meter).toHaveAttribute('aria-valuenow', '95');
    expect(meter).toHaveAttribute('aria-valuetext', '95 %');
    expect(await screen.findByText('Error')).toBeInTheDocument();
    expect(screen.getByText('Scale 0 % to 100 %')).toBeInTheDocument();
    await expectAccessibleInBothThemesOf(container);
  });

  it('says there is no value instead of drawing zero', async () => {
    renderWidget(gauge('pipeline.mer_db'), transport({ data: { 'pipeline.mer_db': { values: [] } } }));
    expect(await screen.findByText('No value now.')).toBeInTheDocument();
    expect(screen.queryByRole('meter')).toBeNull();
  });
});
