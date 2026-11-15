// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { encodeFrame } from '../test/spectrumFixtures';
import { createSocketClient, type SocketLike, type SpectrumSubscriber } from './socket';

/** A socket the test controls: it records what is sent and plays the server's side, text and binary. */
class FakeSocket implements SocketLike {
  static instances: FakeSocket[] = [];
  binaryType = 'blob';
  readyState = 0;
  sent: Record<string, unknown>[] = [];
  onopen: ((event: unknown) => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: unknown) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;

  constructor(readonly url: string) {
    FakeSocket.instances.push(this);
  }

  send(data: string): void {
    this.sent.push(JSON.parse(data) as Record<string, unknown>);
  }

  close(): void {
    this.readyState = 3;
  }

  open(): void {
    this.readyState = 1;
    this.onopen?.({});
  }

  receive(message: unknown): void {
    this.onmessage?.({ data: JSON.stringify(message) });
  }

  receiveBinary(buffer: ArrayBuffer): void {
    this.onmessage?.({ data: buffer });
  }

  drop(): void {
    this.readyState = 3;
    this.onclose?.({});
  }
}

function setup() {
  FakeSocket.instances = [];
  const client = createSocketClient({ createSocket: (url) => new FakeSocket(url), random: () => 0 });
  client.connect();
  const socket = FakeSocket.instances[0];
  if (socket === undefined) throw new Error('no socket');
  return { client, socket };
}

function subscriber(): SpectrumSubscriber & { frames: number[] } {
  const frames: number[] = [];
  return {
    frames,
    onFrame: (frame) => frames.push(frame.seq),
    onSubscribed: vi.fn(),
    onStale: vi.fn(),
    onError: vi.fn(),
  };
}

describe('the spectrum subscription', () => {
  it('asks for the binary channel with its parameters and reads frames of its binary id', () => {
    const { client, socket } = setup();
    const watcher = subscriber();
    client.subscribeSpectrum({ device: 'simulated:sn:demo', width: 512, maxFps: 10 }, watcher);
    expect(socket.binaryType).toBe('arraybuffer');
    socket.open();
    expect(socket.sent).toEqual([
      {
        type: 'subscribe',
        id: 'c1',
        channel: 'spectrum.frames',
        params: { device: 'simulated:sn:demo', width: 512, maxFps: 10 },
      },
    ]);
    socket.receive({ type: 'subscribed', id: 'c1', channel: 'spectrum.frames', binaryId: 5 });
    expect(watcher.onSubscribed).toHaveBeenCalledOnce();
    socket.receiveBinary(encodeFrame({ binaryId: 5, seq: 1, bins: [1, 2] }));
    socket.receiveBinary(encodeFrame({ binaryId: 6, seq: 2, bins: [1, 2] }));
    socket.receiveBinary(encodeFrame({ binaryId: 5, seq: 3, bins: [1, 2] }));
    expect(watcher.frames).toEqual([1, 3]);
  });

  it('leaves out the parameters it was not given and ignores damaged frames', () => {
    const { client, socket } = setup();
    const watcher = subscriber();
    client.subscribeSpectrum({ device: 'd' }, watcher);
    socket.open();
    expect(socket.sent[0]?.['params']).toEqual({ device: 'd' });
    socket.receive({ type: 'subscribed', id: 'c1', channel: 'spectrum.frames', binaryId: 1 });
    socket.receiveBinary(encodeFrame({ bins: [1, 2, 3] }).slice(0, 74));
    expect(watcher.frames).toEqual([]);
  });

  it('subscribes again, with a new binary id, when the connection is back after a loss', () => {
    vi.useFakeTimers();
    try {
      const { client, socket } = setup();
      const watcher = subscriber();
      client.subscribeSpectrum({ device: 'd' }, watcher);
      expect(socket.sent).toEqual([]);
      socket.open();
      socket.receive({ type: 'subscribed', id: 'c1', channel: 'spectrum.frames', binaryId: 1 });
      socket.drop();
      expect(watcher.onStale).toHaveBeenCalledOnce();
      vi.advanceTimersByTime(60_000);
      const next = FakeSocket.instances[1];
      expect(next).toBeDefined();
      next?.open();
      expect(next?.sent).toEqual([{ type: 'subscribe', id: 'c2', channel: 'spectrum.frames', params: { device: 'd' } }]);
      next?.receive({ type: 'subscribed', id: 'c2', channel: 'spectrum.frames', binaryId: 1 });
      next?.receiveBinary(encodeFrame({ binaryId: 1, seq: 8, bins: [1] }));
      expect(watcher.frames).toEqual([8]);
    } finally {
      vi.useRealTimers();
    }
  });

  it('reports a refusal of the server and sends nothing more for it', () => {
    const { client, socket } = setup();
    const watcher = subscriber();
    client.subscribeSpectrum({ device: 'd' }, watcher);
    socket.open();
    const error = { code: 'device.not_connected', class: 'conflict', message: 'not connected', requestId: 'r' };
    socket.receive({ type: 'error', id: 'c1', error });
    expect(watcher.onError).toHaveBeenCalledWith(error);
    socket.receiveBinary(encodeFrame({ binaryId: 1, bins: [1] }));
    expect(watcher.frames).toEqual([]);
  });

  it('unsubscribes when asked to, and replaces the previous subscription when it is asked again', () => {
    const { client, socket } = setup();
    socket.open();
    const first = subscriber();
    const stopFirst = client.subscribeSpectrum({ device: 'a' }, first);
    socket.receive({ type: 'subscribed', id: 'c1', channel: 'spectrum.frames', binaryId: 1 });
    const second = subscriber();
    const stopSecond = client.subscribeSpectrum({ device: 'b' }, second);
    expect(socket.sent.map((message) => message['type'])).toEqual(['subscribe', 'unsubscribe', 'subscribe']);
    socket.receive({ type: 'subscribed', id: 'c3', channel: 'spectrum.frames', binaryId: 2 });
    socket.receiveBinary(encodeFrame({ binaryId: 1, seq: 1, bins: [1] }));
    socket.receiveBinary(encodeFrame({ binaryId: 2, seq: 2, bins: [1] }));
    expect(first.frames).toEqual([]);
    expect(second.frames).toEqual([2]);
    // Stopping the replaced subscription does not touch the new one.
    stopFirst();
    expect(socket.sent).toHaveLength(3);
    stopSecond();
    expect(socket.sent.at(-1)).toMatchObject({ type: 'unsubscribe', channel: 'spectrum.frames' });
    socket.receiveBinary(encodeFrame({ binaryId: 2, seq: 9, bins: [1] }));
    expect(second.frames).toEqual([2]);
  });
});
