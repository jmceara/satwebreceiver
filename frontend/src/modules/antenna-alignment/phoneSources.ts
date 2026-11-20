// SPDX-License-Identifier: GPL-3.0-or-later

import type { OrientationSample } from './phoneSensors';

/**
 * The browser features of the phone alignment, behind two small interfaces so the logic is tested without a phone
 * (task 259): the device orientation (heading and tilt) and the geolocation.
 */

// ---- orientation ---------------------------------------------------------------------------------

export interface OrientationSource {
  /** Whether the page is in a secure context (HTTPS or localhost): the browser gives no sensor otherwise. */
  readonly secureContext: boolean;
  /** Whether the browser has the device orientation at all. */
  readonly available: boolean;
  /** Whether the readings need a permission asked from a user action (iOS). */
  readonly needsPermission: boolean;
  /** Asks the permission; call it from a click. `true` when it was granted. */
  requestPermission: () => Promise<boolean>;
  /** Listens to the readings; returns the function that stops. */
  subscribe: (listener: (sample: OrientationSample) => void) => () => void;
}

/** The slowest rate at which the browser source delivers readings: ten a second is enough for a person turning a dish. */
const MIN_INTERVAL_MS = 100;

interface OrientationEventLike extends Event {
  readonly alpha: number | null;
  readonly beta: number | null;
  readonly gamma: number | null;
  readonly absolute?: boolean;
  /** iOS: the heading from magnetic north, clockwise. */
  readonly webkitCompassHeading?: number;
  /** iOS: the accuracy of that heading in degrees; negative when invalid. */
  readonly webkitCompassAccuracy?: number;
}

type PermissionedEvent = { requestPermission?: () => Promise<'granted' | 'denied'> };

/** The source of the browser; `null` outside a browser. */
export function browserOrientationSource(): OrientationSource | null {
  if (typeof window === 'undefined') return null;
  const win = window;
  const eventClass = (win as unknown as { DeviceOrientationEvent?: PermissionedEvent }).DeviceOrientationEvent;
  const available = eventClass !== undefined;
  const requester = eventClass?.requestPermission;
  return {
    secureContext: win.isSecureContext,
    available,
    needsPermission: typeof requester === 'function',
    requestPermission: async () => {
      if (typeof requester !== 'function') return true;
      try {
        return (await requester.call(eventClass)) === 'granted';
      } catch {
        return false;
      }
    },
    subscribe: (listener) => {
      let last = 0;
      let sawAbsolute = false;
      const handle = (event: Event, absoluteEvent: boolean) => {
        const e = event as OrientationEventLike;
        const now = Date.now();
        if (now - last < MIN_INTERVAL_MS) return;
        if (e.alpha === null || e.beta === null || e.gamma === null) return;
        if (absoluteEvent) sawAbsolute = true;
        else if (sawAbsolute) return;
        last = now;
        const compass = e.webkitCompassHeading;
        if (typeof compass === 'number' && Number.isFinite(compass)) {
          // iOS gives the heading from magnetic north directly; alpha is turned to agree with it.
          const accuracy = e.webkitCompassAccuracy;
          listener({
            alpha: (360 - compass) % 360,
            beta: e.beta,
            gamma: e.gamma,
            absolute: true,
            accuracyDeg: typeof accuracy === 'number' && accuracy >= 0 ? accuracy : null,
          });
          return;
        }
        listener({ alpha: e.alpha, beta: e.beta, gamma: e.gamma, absolute: absoluteEvent || e.absolute === true, accuracyDeg: null });
      };
      const onAbsolute = (event: Event) => {
        handle(event, true);
      };
      const onRelative = (event: Event) => {
        handle(event, false);
      };
      win.addEventListener('deviceorientationabsolute', onAbsolute);
      win.addEventListener('deviceorientation', onRelative);
      return () => {
        win.removeEventListener('deviceorientationabsolute', onAbsolute);
        win.removeEventListener('deviceorientation', onRelative);
      };
    },
  };
}

// ---- location ------------------------------------------------------------------------------------

/** What the browser found for the position of the phone. */
export interface DetectedPosition {
  readonly latitude: number;
  readonly longitude: number;
  /** Height above the ellipsoid in meters; `null` when the browser does not know it. */
  readonly altitudeM: number | null;
  /** Horizontal accuracy in meters; `null` when the browser gives none. */
  readonly accuracyM: number | null;
}

/** Why a position was not found. */
export type PositionFailure = 'denied' | 'unavailable' | 'timeout' | 'insecure' | 'unsupported';

export class PositionError extends Error {
  constructor(readonly reason: PositionFailure) {
    super(reason);
    this.name = 'PositionError';
  }
}

export interface PositionService {
  /** Asks the browser for the position once; rejects with a `PositionError`. */
  detect: () => Promise<DetectedPosition>;
}

/** The geolocation of the browser; `null` outside a browser or when it has none. */
export function browserPositionService(): PositionService | null {
  if (typeof navigator === 'undefined' || !('geolocation' in navigator)) return null;
  const geolocation = navigator.geolocation;
  return {
    detect: () =>
      new Promise<DetectedPosition>((resolve, reject) => {
        if (typeof window !== 'undefined' && !window.isSecureContext) {
          reject(new PositionError('insecure'));
          return;
        }
        geolocation.getCurrentPosition(
          (position) => {
            const { latitude, longitude, altitude, accuracy } = position.coords;
            resolve({
              latitude,
              longitude,
              altitudeM: typeof altitude === 'number' && Number.isFinite(altitude) ? altitude : null,
              accuracyM: Number.isFinite(accuracy) ? accuracy : null,
            });
          },
          (error) => {
            // 1 permission denied, 2 position unavailable, 3 timeout (the codes of GeolocationPositionError).
            reject(new PositionError(error.code === 1 ? 'denied' : error.code === 3 ? 'timeout' : 'unavailable'));
          },
          { enableHighAccuracy: true, timeout: 20_000, maximumAge: 0 },
        );
      }),
  };
}
