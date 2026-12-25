// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

/**
 * Whether the element is on the screen; `true` where the browser cannot tell. A widget with a feed of several messages a second
 * follows it only then: the station computes and sends nothing for a widget nobody sees.
 */
export function useOnScreen(element: HTMLElement | null): boolean {
  const [seen, setSeen] = useState(typeof IntersectionObserver === 'undefined');
  useEffect(() => {
    if (element === null || typeof IntersectionObserver === 'undefined') return undefined;
    const observer = new IntersectionObserver((entries) => {
      setSeen(entries.at(-1)?.isIntersecting === true);
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [element]);
  return seen;
}
