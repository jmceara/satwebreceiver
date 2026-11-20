// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { PositionError, browserOrientationSource, browserPositionService } from './phoneSources';
import type { OrientationSample } from './phoneSensors';

const win = window as unknown as Record<string, unknown>;

function setSecure(value: boolean) {
  Object.defineProperty(window, 'isSecureContext', { value, configurable: true });
}

function fire(type: 'deviceorientation' | 'deviceorientationabsolute', fields: Record<string, unknown>) {
  window.dispatchEvent(Object.assign(new Event(type), fields));
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_000_000);
  setSecure(true);
});

afterEach(() => {
  vi.useRealTimers();
  delete win.DeviceOrientationEvent;
  Reflect.deleteProperty(navigator, 'geolocation');
});

describe('the orientation of the browser', () => {
  it('says it is unavailable when the browser has no device orientation', () => {
    Object.defineProperty(window, 'DeviceOrientationEvent', { value: undefined, configurable: true });
    const source = browserOrientationSource();
    expect(source?.available).toBe(false);
  });

  it('says it is not a secure context over plain HTTP', () => {
    win.DeviceOrientationEvent = {};
    setSecure(false);
    expect(browserOrientationSource()?.secureContext).toBe(false);
  });

  it('needs no permission where the browser does not ask for one, and grants at once', async () => {
    win.DeviceOrientationEvent = {};
    const source = browserOrientationSource();
    expect(source?.available).toBe(true);
    expect(source?.needsPermission).toBe(false);
    await expect(source?.requestPermission()).resolves.toBe(true);
  });

  it('asks the permission where the browser requires it, and reports a refusal or an error as a refusal', async () => {
    const request = vi.fn<() => Promise<'granted' | 'denied'>>(() => Promise.resolve('granted'));
    win.DeviceOrientationEvent = { requestPermission: request };
    const source = browserOrientationSource();
    expect(source?.needsPermission).toBe(true);
    await expect(source?.requestPermission()).resolves.toBe(true);
    request.mockResolvedValueOnce('denied');
    await expect(source?.requestPermission()).resolves.toBe(false);
    request.mockRejectedValueOnce(new Error('no gesture'));
    await expect(source?.requestPermission()).resolves.toBe(false);
  });

  it('delivers an absolute reading from the absolute event, and then ignores the relative event of the same movement', () => {
    win.DeviceOrientationEvent = {};
    const source = browserOrientationSource();
    const seen: OrientationSample[] = [];
    const stop = source?.subscribe((sample) => seen.push(sample));
    fire('deviceorientationabsolute', { alpha: 270, beta: 10, gamma: 2, absolute: true });
    vi.setSystemTime(1_000_200);
    fire('deviceorientation', { alpha: 12, beta: 10, gamma: 2, absolute: false });
    expect(seen).toEqual([{ alpha: 270, beta: 10, gamma: 2, absolute: true, accuracyDeg: null }]);
    stop?.();
    vi.setSystemTime(1_000_400);
    fire('deviceorientationabsolute', { alpha: 1, beta: 1, gamma: 1, absolute: true });
    expect(seen).toHaveLength(1);
  });

  it('marks a reading relative when the browser gives no absolute one', () => {
    win.DeviceOrientationEvent = {};
    const seen: OrientationSample[] = [];
    browserOrientationSource()?.subscribe((sample) => seen.push(sample));
    fire('deviceorientation', { alpha: 40, beta: 5, gamma: 1, absolute: false });
    expect(seen[0]?.absolute).toBe(false);
  });

  it('turns the compass heading of iOS into the same angles, with its accuracy, and drops a negative accuracy', () => {
    win.DeviceOrientationEvent = {};
    const seen: OrientationSample[] = [];
    browserOrientationSource()?.subscribe((sample) => seen.push(sample));
    fire('deviceorientation', { alpha: 12, beta: 30, gamma: 0, webkitCompassHeading: 90, webkitCompassAccuracy: 10 });
    vi.setSystemTime(1_000_300);
    fire('deviceorientation', { alpha: 12, beta: 30, gamma: 0, webkitCompassHeading: 90, webkitCompassAccuracy: -1 });
    expect(seen[0]).toEqual({ alpha: 270, beta: 30, gamma: 0, absolute: true, accuracyDeg: 10 });
    expect(seen[1]?.accuracyDeg).toBeNull();
  });

  it('keeps a rate of ten readings a second and skips readings with no angles', () => {
    win.DeviceOrientationEvent = {};
    const seen: OrientationSample[] = [];
    browserOrientationSource()?.subscribe((sample) => seen.push(sample));
    fire('deviceorientationabsolute', { alpha: 1, beta: 1, gamma: 1, absolute: true });
    vi.setSystemTime(1_000_030);
    fire('deviceorientationabsolute', { alpha: 2, beta: 1, gamma: 1, absolute: true });
    vi.setSystemTime(1_000_150);
    fire('deviceorientationabsolute', { alpha: null, beta: null, gamma: null, absolute: true });
    expect(seen).toHaveLength(1);
  });
});

describe('the location of the browser', () => {
  function geolocation(impl: (ok: (position: unknown) => void, fail: (error: { code: number }) => void) => void) {
    Object.defineProperty(navigator, 'geolocation', { value: { getCurrentPosition: impl }, configurable: true });
  }

  it('has no service without a geolocation', () => {
    expect(browserPositionService()).toBeNull();
  });

  it('reports the position with its accuracy and the height when the browser knows it', async () => {
    geolocation((ok) => {
      ok({ coords: { latitude: -23.5, longitude: -46.6, altitude: 760.4, accuracy: 12.3 } });
    });
    await expect(browserPositionService()?.detect()).resolves.toEqual({ latitude: -23.5, longitude: -46.6, altitudeM: 760.4, accuracyM: 12.3 });
  });

  it('leaves the height out when the browser has none', async () => {
    geolocation((ok) => {
      ok({ coords: { latitude: 1, longitude: 2, altitude: null, accuracy: 30 } });
    });
    const found = await browserPositionService()?.detect();
    expect(found?.altitudeM).toBeNull();
  });

  it.each([
    [1, 'denied'],
    [2, 'unavailable'],
    [3, 'timeout'],
  ])('maps the error code %i to %s', async (code, reason) => {
    geolocation((_ok, fail) => {
      fail({ code });
    });
    const error = await browserPositionService()
      ?.detect()
      .catch((caught: unknown) => caught);
    expect(error).toBeInstanceOf(PositionError);
    expect((error as PositionError).reason).toBe(reason);
  });

  it('does not ask the browser outside a secure context', async () => {
    const asked = vi.fn();
    geolocation(asked);
    setSecure(false);
    const error = await browserPositionService()
      ?.detect()
      .catch((caught: unknown) => caught);
    expect((error as PositionError).reason).toBe('insecure');
    expect(asked).not.toHaveBeenCalled();
  });
});
