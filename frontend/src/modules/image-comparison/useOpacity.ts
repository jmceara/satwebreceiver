// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

/**
 * The opacity of the fade, kept in the address and shown at once. The slider is moved by the keyboard
 * as fast as the keys repeat, so the value it shows cannot wait for the address to come back from the
 * router: it is held here, written to the address as it changes, and taken from the address again only
 * when the address changes by itself (back and forward, a copied address), not for the values written here.
 */
export function useOpacity(inAddress: number, write: (percent: number) => void): readonly [number, (percent: number) => void] {
  const [value, setValue] = useState(inAddress);
  // The values written to the address that have not come back from it yet.
  const written = useRef(new Set<number>());
  const latest = useRef(inAddress);

  useEffect(() => {
    if (written.current.has(inAddress)) {
      // Everything written has arrived once the newest value has.
      if (inAddress === latest.current) written.current.clear();
      return;
    }
    latest.current = inAddress;
    setValue(inAddress);
  }, [inAddress]);

  const change = useCallback(
    (percent: number) => {
      written.current.add(percent);
      latest.current = percent;
      setValue(percent);
      write(percent);
    },
    [write],
  );
  return [value, change];
}
