// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import type { DeviceClass } from './types';

/** Width below which the screen is a phone, and from which it is a computer (ADR-044 decision 2). */
export const PHONE_BELOW = 768;
export const PC_FROM = 1100;

/**
 * The one function that decides the class for the engine and the menu: a width below 768 px, or a
 * coarse pointer with a height below 500 px (a phone on its side), is a phone; 768 to 1099 px a tablet;
 * from 1100 px a computer.
 */
export function deviceClass(width: number, height: number, coarsePointer: boolean): DeviceClass {
  if (width < PHONE_BELOW || (coarsePointer && height < 500)) return 'phone';
  return width < PC_FROM ? 'tablet' : 'pc';
}

function current(): DeviceClass {
  if (typeof window === 'undefined') return 'pc';
  const coarse = typeof window.matchMedia === 'function' && window.matchMedia('(pointer: coarse)').matches;
  return deviceClass(window.innerWidth, window.innerHeight, coarse);
}

/** The class of this screen, updated when it is resized or turned. */
export function useDeviceClass(): DeviceClass {
  const [value, setValue] = useState<DeviceClass>(current);
  useEffect(() => {
    const update = () => {
      setValue(current());
    };
    window.addEventListener('resize', update);
    window.addEventListener('orientationchange', update);
    update();
    return () => {
      window.removeEventListener('resize', update);
      window.removeEventListener('orientationchange', update);
    };
  }, []);
  return value;
}
