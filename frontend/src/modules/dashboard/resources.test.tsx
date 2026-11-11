// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { Measurement, MonitorSnapshot } from '../../api/types';
import type { SocketSubscriber } from '../../api/socket';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { ResourcesBlock } from './ResourcesBlock';
import type { MonitorServices } from './useMonitor';

const GIB = 1024 ** 3;
const MIB = 1024 ** 2;

function measurement(
  name: string,
  unit: string,
  value: number | string | null,
  extra: Partial<Measurement> = {},
): Measurement {
  return {
    name,
    unit,
    value,
    provenance: value === null ? 'unavailable' : 'measured',
    sampledAt: value === null ? null : '2026-11-10T14:03:07.120Z',
    thresholds: null,
    ...extra,
  };
}

/** A Raspberry Pi 4 under load: CPU normal, memory at the warning level, temperature at the error level. */
function snapshot(overrides: Measurement[] = []): MonitorSnapshot {
  const base: Measurement[] = [
    measurement('cpu.usage_percent', 'percent', 37.46, { thresholds: { warning: 80, error: 95 } }),
    measurement('cpu.process_percent', 'percent', 2.14),
    ...[12, 40, 31, 66].map((v, i) => measurement(`cpu.core${String(i)}_percent`, 'percent', v)),
    measurement('memory.total_bytes', 'bytes', 4 * GIB),
    measurement('memory.used_bytes', 'bytes', 3.5 * GIB),
    measurement('memory.used_percent', 'percent', 87.5, { thresholds: { warning: 80, error: 92 } }),
    measurement('memory.process_bytes', 'bytes', 96 * MIB),
    measurement('temperature.cpu_celsius', 'celsius', 81.2, { thresholds: { warning: 70, error: 80 } }),
    measurement('temperature.throttled', 'flag', 1),
    // A 32 GB SD card, 91 % used: above the warning level, below the error level.
    measurement('storage.volume0_mount', 'text', '/'),
    measurement('storage.volume0_total_bytes', 'bytes', 32 * GIB),
    measurement('storage.volume0_available_bytes', 'bytes', 2.9 * GIB),
    measurement('storage.volume0_used_percent', 'percent', 91, { thresholds: { warning: 85, error: 95 } }),
    measurement('storage.data_bytes', 'bytes', 14.5 * GIB),
    measurement('storage.logs_bytes', 'bytes', 120 * MIB, { provenance: 'estimate' }),
    measurement('storage.recordings_bytes', 'bytes', null),
  ];
  const names = new Set(overrides.map((m) => m.name));
  return {
    sequence: 5,
    time: '2026-11-10T14:03:07.120Z',
    degradationLevel: 'normal',
    measurements: [...base.filter((m) => !names.has(m.name)), ...overrides],
  };
}

function services(answer: () => Promise<MonitorSnapshot>) {
  const subscribers = new Set<SocketSubscriber<MonitorSnapshot>>();
  const value: MonitorServices = {
    api: { getMonitorSnapshot: vi.fn(answer) },
    socket: {
      subscribeMonitor: (subscriber) => {
        subscribers.add(subscriber);
        return () => subscribers.delete(subscriber);
      },
    },
  };
  return { value, subscribers };
}

const settle = () => act(async () => { await Promise.resolve(); });

async function show(data: MonitorSnapshot, language?: 'pt-BR', connection: 'open' | 'reconnecting' = 'open') {
  const s = services(() => Promise.resolve(data));
  render(
    <TestProviders socketClient={fakeSocketClient(connection)} language={language}>
      <ResourcesBlock services={s.value} />
    </TestProviders>,
  );
  await settle();
  return s;
}

describe('the resources block', () => {
  it('shows real CPU, memory and temperature with the thresholds of the backend', async () => {
    await show(snapshot());
    const cpu = screen.getByRole('meter', { name: 'CPU' });
    expect(cpu).toHaveAttribute('aria-valuenow', '37.5');
    const memory = screen.getByRole('meter', { name: 'Memory' });
    expect(memory).toHaveAttribute('aria-valuenow', '87.5');
    expect(memory.closest('.meter')).toHaveClass('warning');
    const temperature = screen.getByRole('meter', { name: 'Temperature' });
    expect(temperature).toHaveAttribute('aria-valuenow', '81.2');
    expect(temperature.closest('.meter')).toHaveClass('error');
    expect(screen.getByText('error level reached')).toBeInTheDocument();
    expect(cpu.closest('.meter')).not.toHaveClass('warning', 'error');
  });

  it('adds the application share, the core count, the memory in bytes and the throttling', async () => {
    await show(snapshot());
    expect(screen.getByText(/This application/)).toHaveTextContent('This application: 2.1 % · 4 cores');
    expect(screen.getByText(/of 4 GiB/)).toHaveTextContent('3.5 GiB of 4 GiB · application 96 MiB');
    expect(screen.getByText(/Throttling/)).toHaveTextContent('Throttling: active');
  });

  it('shows an unavailable temperature as "—" and hides the throttling the platform does not report', async () => {
    await show(
      snapshot([
        measurement('temperature.cpu_celsius', 'celsius', null, { thresholds: { warning: 70, error: 80 } }),
        measurement('temperature.throttled', 'flag', null),
      ]),
    );
    const bar = screen.getByRole('img', { name: 'Temperature: No value available' });
    expect(within(bar.closest('.meter') as HTMLElement).getByRole('img', { name: 'No value available' })).toBeInTheDocument();
    expect(screen.queryByRole('meter', { name: 'Temperature' })).toBeNull();
    expect(screen.queryByText(/Throttling/)).toBeNull();
  });

  it('shows no value when no source provides the measurement, never zero', async () => {
    await show({ ...snapshot(), measurements: [] });
    expect(screen.queryAllByRole('meter')).toHaveLength(0);
    for (const name of ['CPU', 'Memory', 'Temperature']) {
      expect(screen.getByRole('img', { name: `${name}: No value available` })).toBeInTheDocument();
    }
  });

  it('labels an estimate', async () => {
    await show(
      snapshot([
        measurement('temperature.cpu_celsius', 'celsius', 55, { provenance: 'estimate', thresholds: { warning: 70, error: 80 } }),
      ]),
    );
    const temperature = screen.getByRole('meter', { name: 'Temperature' }).closest('.meter') as HTMLElement;
    expect(within(temperature).getByText('estimated')).toBeInTheDocument();
  });

  it('shows the available space of the volume with its threshold state', async () => {
    await show(snapshot());
    const storage = screen.getByRole('meter', { name: 'Storage (/)' });
    expect(storage).toHaveAttribute('aria-valuenow', '91');
    expect(storage.closest('.meter')).toHaveClass('warning');
    expect(screen.getByText('2.9 GiB available of 32 GiB')).toBeInTheDocument();
  });

  it('lists the space used per category, labels a partial count and shows a missing directory as "—"', async () => {
    await show(snapshot());
    const list = screen.getByText('Space used by').closest('div') as HTMLElement;
    const row = (label: string) => within(list).getByText(label).closest('li') as HTMLElement;
    expect(row('Data directory')).toHaveTextContent('14.5 GiB');
    expect(row('Logs')).toHaveTextContent('120 MiB');
    expect(row('Logs')).toHaveTextContent('estimated');
    expect(within(row('IQ recordings')).getByRole('img', { name: 'No value available' })).toBeInTheDocument();
  });

  it('shows storage as unavailable when no source reports a volume, and no category list', async () => {
    await show({ ...snapshot(), measurements: [] });
    expect(screen.getByRole('img', { name: 'Storage: No value available' })).toBeInTheDocument();
    expect(screen.queryByText('Space used by')).toBeNull();
  });

  it('follows the pushed snapshots and marks the values outdated when the connection is lost', async () => {
    const s = await show(snapshot(), undefined, 'reconnecting');
    expect(screen.getAllByText('outdated').length).toBeGreaterThan(0);
    act(() => {
      for (const subscriber of s.subscribers) {
        const data = snapshot([measurement('cpu.usage_percent', 'percent', 91, { thresholds: { warning: 80, error: 95 } })]);
        subscriber.onEvent({ channel: 'monitor.snapshot', seq: 1, time: data.time, dropped: 0, data: { ...data, sequence: 6 } });
      }
    });
    expect(screen.getByRole('meter', { name: 'CPU' })).toHaveAttribute('aria-valuenow', '91');
  });

  it('shows the loading and the error patterns', async () => {
    const pending = services(() => new Promise(() => undefined));
    const { unmount } = render(
      <TestProviders>
        <ResourcesBlock services={pending.value} />
      </TestProviders>,
    );
    expect(screen.getByRole('status', { busy: true })).toBeInTheDocument();
    unmount();
    const failing = services(() => Promise.reject(new Error('down')));
    render(
      <TestProviders>
        <ResourcesBlock services={failing.value} />
      </TestProviders>,
    );
    await settle();
    expect(screen.getAllByRole('alert').some((element) => element.classList.contains('error'))).toBe(true);
  });

  it('is in Brazilian Portuguese', async () => {
    await show(snapshot(), 'pt-BR');
    expect(screen.getByRole('meter', { name: 'Memória' })).toBeInTheDocument();
    expect(screen.getByRole('meter', { name: 'Temperatura' })).toBeInTheDocument();
    expect(screen.getByText(/Esta aplicação/)).toHaveTextContent('Esta aplicação: 2,1 % · 4 núcleos');
    expect(screen.getByText(/de 4 GiB/)).toHaveTextContent('3,5 GiB de 4 GiB · aplicação 96 MiB');
    expect(screen.getByText(/Limitação térmica/)).toHaveTextContent('Limitação térmica: ativa');
    expect(screen.getByText('nível de erro atingido')).toBeInTheDocument();
    expect(screen.getByRole('meter', { name: 'Armazenamento (/)' })).toHaveAttribute('aria-valuenow', '91');
    expect(screen.getByText('2,9 GiB livres de 32 GiB')).toBeInTheDocument();
    expect(screen.getByText('Espaço usado por')).toBeInTheDocument();
    expect(screen.getByText('Diretório de dados')).toBeInTheDocument();
  });

  it('has no accessibility violation in both themes', async () => {
    const s = services(() => Promise.resolve(snapshot()));
    await expectAccessibleInBothThemes(
      <TestProviders>
        <ResourcesBlock services={s.value} />
      </TestProviders>,
    );
  });
});
