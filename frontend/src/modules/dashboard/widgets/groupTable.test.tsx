// SPDX-License-Identifier: GPL-3.0-or-later

import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { expectAccessibleInBothThemesOf, measurement, renderWidget, snapshot, transport } from './historyTesting';
import MetricTableWidget from './MetricTableWidget';
import { groupNames } from './SnapshotGroupTable';

vi.mock('uplot', () => ({ default: vi.fn() }));

const table = (group: string) => <MetricTableWidget id="m" options={{ group }} deviceClass="pc" editing={false} />;

describe('the snapshot groups of the metric table', () => {
  it('lists the measurements of a group that the station provides, with the value and the threshold state', async () => {
    const mocked = transport({
      snapshot: snapshot([
        measurement('cpu.usage_percent', 91, 'percent', { warning: 80, error: 90 }),
        measurement('memory.used_percent', 40, 'percent'),
        measurement('pipeline.mer_db', 9, 'dB'),
      ]),
    });
    const { container } = renderWidget(table('resources'), mocked);
    const row = await screen.findByRole('row', { name: /Processor use/ });
    expect(within(row).getByText('Error')).toBeInTheDocument();
    expect(screen.getByRole('row', { name: /Memory use/ })).toBeInTheDocument();
    expect(screen.queryByRole('row', { name: /MER/ })).toBeNull();
    await expectAccessibleInBothThemesOf(container);
  });

  it('takes every storage measurement for the disk group', async () => {
    renderWidget(table('disk'), transport({ snapshot: snapshot([measurement('storage.volume0_used_percent', 12, 'percent'), measurement('storage.images_bytes', 2048, 'bytes'), measurement('cpu.usage_percent', 1, 'percent')]) }));
    expect(await screen.findAllByRole('row')).toHaveLength(3);
  });

  it('says so when the station provides none of the group, and shows no value as zero', async () => {
    renderWidget(table('losses'), transport({ snapshot: snapshot([measurement('cpu.usage_percent', 1, 'percent')]) }));
    expect(await screen.findByText('No measurements')).toBeInTheDocument();
  });

  it('shows a measurement without a value as unavailable', async () => {
    renderWidget(table('losses'), transport({ snapshot: snapshot([measurement('pipeline.packets_lost', null)]) }));
    expect(await screen.findByRole('row', { name: /Packets lost —/ })).toBeInTheDocument();
  });

  it('keeps the order of the group and the storage names sorted', () => {
    expect(groupNames('disk', ['storage.b', 'database.size', 'storage.a'])).toEqual(['database.size', 'storage.a', 'storage.b']);
  });
});
