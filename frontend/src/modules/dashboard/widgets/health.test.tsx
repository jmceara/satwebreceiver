// SPDX-License-Identifier: GPL-3.0-or-later

import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import HealthSummaryWidget from './HealthSummaryWidget';
import { expectAccessibleInBothThemesOf, measurement, renderWidget, snapshot, transport } from './historyTesting';

vi.mock('uplot', () => ({ default: vi.fn() }));

const widget = () => <HealthSummaryWidget />;

const GOOD = {
  'pipeline.running': { values: [1, 1, 1] },
  'pipeline.packets_received': { values: [0, 900, 1800], change: 1800 },
  'pipeline.packets_lost': { values: [0, 50, 100], change: 100 },
  'pipeline.locked': { values: [1, 1, 1], mean: 0.75 },
  'pipeline.mer_db': { values: [7, 7, 7], mean: 7 },
  'pipeline.sync_losses': { values: [0, 1, 2], change: 2 },
};

describe('the health summary', () => {
  it('shows the proposed score from real inputs, labelled as an estimate, with each part', async () => {
    const mocked = transport({ data: GOOD, snapshot: snapshot([measurement('pipeline.running', 1), measurement('cpu.usage_percent', 85, 'percent', { warning: 80, error: 90 })]) });
    renderWidget(widget(), mocked);
    // loss 100/1900 = 5.26 % -> 6; lock 25 % unlocked -> 5; margin (9 - 7) x 2.2 = 4; sync 2 x 1.6 = 3; computer warning = 4.
    expect(await screen.findByText('78')).toBeInTheDocument();
    expect(screen.getByText('Estimate')).toBeInTheDocument();
    expect(screen.getByText('Fair')).toBeInTheDocument();
    expect(screen.getByText('An estimate from the last hour, not a measurement.')).toBeInTheDocument();
    const parts = screen.getByRole('list', { name: 'Parts of the estimate' });
    expect(parts).toHaveTextContent('Packet loss');
    expect(parts).toHaveTextContent('takes 6 points');
    expect(parts).toHaveTextContent('takes 4 points');
    // One hour of history, asked once.
    expect(mocked.queries.every((query) => query.range === '1h')).toBe(true);
  });

  it('explains the formula in a disclosure', async () => {
    const user = userEvent.setup();
    renderWidget(widget(), transport({ data: GOOD, snapshot: snapshot([measurement('pipeline.running', 1)]) }));
    const button = await screen.findByRole('button', { name: 'How is this calculated?' });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    await user.click(button);
    expect(button).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText(/Score = 100 minus the points taken/)).toBeInTheDocument();
    expect(screen.getByText(/The estimate raises no alert and controls nothing/)).toBeInTheDocument();
  });

  it('shows no score, and why, without a running pipeline', async () => {
    renderWidget(widget(), transport({ data: { ...GOOD, 'pipeline.running': { values: [0, 0] } }, snapshot: snapshot([measurement('pipeline.running', 0)]) }));
    expect(await screen.findByText('No score: no pipeline is running.')).toBeInTheDocument();
    expect(screen.getByText('Estimate')).toBeInTheDocument();
  });

  it('shows no score while the loss has no data', async () => {
    renderWidget(widget(), transport({ data: { ...GOOD, 'pipeline.packets_received': { values: [null], change: null }, 'pipeline.packets_lost': { values: [null], change: null } }, snapshot: snapshot([measurement('pipeline.running', 1)]) }));
    expect(await screen.findByText(/No score: no packets were received in the last hour/)).toBeInTheDocument();
  });

  it('says that the score is for all the pipelines when more than one runs', async () => {
    renderWidget(widget(), transport({ data: GOOD, snapshot: snapshot([measurement('pipeline.running', 2)]) }));
    expect(await screen.findByText('2 pipelines are running: the score is for all of them together.')).toBeInTheDocument();
  });

  it('does not count a part without data and lists it', async () => {
    const without = Object.fromEntries(Object.entries(GOOD).filter(([name]) => name !== 'pipeline.mer_db'));
    renderWidget(widget(), transport({ data: without, snapshot: snapshot([measurement('pipeline.running', 1)]) }));
    const margin = (await screen.findByText('Signal margin')).closest('li') as HTMLElement;
    expect(margin).toHaveTextContent('not counted');
    expect(margin).toHaveAttribute('data-state', 'none');
  });

  it('is accessible in both themes', async () => {
    const { container } = renderWidget(widget(), transport({ data: GOOD, snapshot: snapshot([measurement('pipeline.running', 1)]) }));
    await screen.findByText('Estimate');
    await expectAccessibleInBothThemesOf(container);
  });
});
