// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import sample from '../../../../tests/data/api/monitor-snapshot.json';
import type { SocketSubscriber } from '../../api/socket';
import type { MonitorSnapshot } from '../../api/types';
import { MeasurementValue } from '../../components/MeasurementValue';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import { useMonitor, type MonitorServices } from './useMonitor';

const SNAPSHOT = sample as MonitorSnapshot;

function Probe({ services }: { readonly services: MonitorServices }) {
  const monitor = useMonitor(services);
  if (monitor.status !== 'ready') return <p>{monitor.status}</p>;
  const names = ['general.uptime', 'general.hardware_model', 'memory.used_percent', 'cpu.temperature_celsius'];
  return (
    <div>
      <p data-testid="sequence">{monitor.snapshot.sequence}</p>
      {names.map((name) => {
        const measurement = monitor.measurement(name);
        return (
          <p key={name} data-testid={name}>
            {measurement === undefined ? 'unknown' : <MeasurementValue measurement={measurement} stale={monitor.stale} />}
          </p>
        );
      })}
      <p data-testid="nothing">{monitor.measurement('nothing.here') === undefined ? 'none' : 'some'}</p>
    </div>
  );
}

function harness(answer: () => Promise<MonitorSnapshot>) {
  const subscribers = new Set<SocketSubscriber<MonitorSnapshot>>();
  const services: MonitorServices = {
    api: { getMonitorSnapshot: vi.fn(answer) },
    socket: {
      subscribeMonitor: (subscriber) => {
        subscribers.add(subscriber);
        return () => subscribers.delete(subscriber);
      },
    },
  };
  let seq = 0;
  const push = (data: MonitorSnapshot) => {
    seq += 1;
    for (const subscriber of subscribers) {
      subscriber.onEvent({ channel: 'monitor.snapshot', seq, time: data.time, dropped: 0, data });
    }
  };
  return { services, push, subscribers };
}

const settle = () => act(async () => { await Promise.resolve(); });

function renderProbe(h: ReturnType<typeof harness>, language?: 'en' | 'pt-BR', state: 'open' | 'reconnecting' = 'open') {
  return render(
    <TestProviders socketClient={fakeSocketClient(state)} language={language}>
      <Probe services={h.services} />
    </TestProviders>,
  );
}

describe('the monitoring store', () => {
  it('shows nothing but the loading state before the first answer', () => {
    renderProbe(harness(() => new Promise(() => undefined)));
    expect(screen.getByText('loading')).toBeInTheDocument();
  });

  it('shows the error state when the request fails and nothing was pushed', async () => {
    renderProbe(harness(() => Promise.reject(new Error('down'))));
    await settle();
    expect(screen.getByText('error')).toBeInTheDocument();
  });

  it('presents real, unavailable and estimated values in English', async () => {
    renderProbe(harness(() => Promise.resolve(SNAPSHOT)), 'en');
    await settle();
    expect(screen.getByTestId('general.uptime')).toHaveTextContent('3,725 s');
    expect(screen.getByTestId('general.hardware_model')).not.toHaveTextContent(/\d/);
    expect(screen.getByRole('img', { name: 'No value available' })).toBeInTheDocument();
    expect(screen.getByTestId('memory.used_percent')).toHaveTextContent('41.5 %');
    expect(screen.getByTestId('memory.used_percent')).not.toHaveTextContent('estimated');
    expect(screen.getByTestId('cpu.temperature_celsius')).toHaveTextContent('52 °C');
    expect(screen.getByTestId('cpu.temperature_celsius')).toHaveTextContent('estimated');
    expect(screen.getByTestId('nothing')).toHaveTextContent('none');
  });

  it('presents them in Brazilian Portuguese', async () => {
    renderProbe(harness(() => Promise.resolve(SNAPSHOT)), 'pt-BR');
    await settle();
    expect(screen.getByTestId('general.uptime')).toHaveTextContent('3.725 s');
    expect(screen.getByRole('img', { name: 'Nenhum valor disponível' })).toBeInTheDocument();
    expect(screen.getByTestId('memory.used_percent')).toHaveTextContent('41,5 %');
    expect(screen.getByTestId('cpu.temperature_celsius')).toHaveTextContent('estimado');
  });

  it('takes the pushed snapshot when it is newer and keeps the newer one when a late answer arrives', async () => {
    let resolve: (snapshot: MonitorSnapshot) => void = () => undefined;
    const h = harness(() => new Promise((done) => { resolve = done; }));
    renderProbe(h);
    act(() => {
      h.push({ ...SNAPSHOT, sequence: 9 });
    });
    expect(screen.getByTestId('sequence')).toHaveTextContent('9');
    await act(async () => { resolve({ ...SNAPSHOT, sequence: 4 }); await Promise.resolve(); });
    expect(screen.getByTestId('sequence')).toHaveTextContent('9');
    act(() => {
      h.push({ ...SNAPSHOT, sequence: 10 });
    });
    expect(screen.getByTestId('sequence')).toHaveTextContent('10');
  });

  it('marks the values outdated while the connection is lost', async () => {
    renderProbe(harness(() => Promise.resolve(SNAPSHOT)), 'en', 'reconnecting');
    await settle();
    expect(screen.getByTestId('general.uptime')).toHaveTextContent('outdated');
  });

  it('unsubscribes when the screen is left', async () => {
    const h = harness(() => Promise.resolve(SNAPSHOT));
    const view = renderProbe(h);
    await settle();
    expect(h.subscribers.size).toBe(1);
    view.unmount();
    expect(h.subscribers.size).toBe(0);
  });
});
