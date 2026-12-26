// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect } from 'react';

import { api } from '../api';
import { setServerTimeZone } from './serverClock';

/** Reads the time zone of the server once; a failure changes nothing. */
export function useServerTimeZone(): void {
  useEffect(() => {
    const controller = new AbortController();
    api.getSystemInfo({ signal: controller.signal }).then(
      (info) => {
        setServerTimeZone(info.timeZone);
      },
      () => undefined,
    );
    return () => {
      controller.abort();
    };
  }, []);
}
