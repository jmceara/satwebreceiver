// SPDX-License-Identifier: GPL-3.0-or-later

import { vi } from 'vitest';
import { createElement } from 'react';
import '@testing-library/jest-dom/vitest';

import { cleanup, configure } from '@testing-library/react';
import { afterEach } from 'vitest';

// jsdom draws nothing: a canvas has no context, which the plot handles (tests of drawing pass a recording one).
HTMLCanvasElement.prototype.getContext = () => null;
// jsdom does not scroll either: the pages that move to a card on a click find a function that does nothing.
Element.prototype.scrollIntoView = () => undefined;

// `waitFor` and `findBy*` wait for a condition, not for a time: the 1 s default is a hang bound that a saturated
// machine can pass while the browser APIs (file reads, timers) are still on their way. Keep it far above any load.
configure({ asyncUtilTimeout: 30_000 });

afterEach(() => {
  cleanup();
});

// jsdom fetches no picture: the suites see the plain image at its address. The loading itself has its own suite
// (components/ProgressPicture.test.tsx), which takes this replacement off.
vi.mock('../components/ProgressPicture', () => ({
  ProgressPicture: (props: Record<string, unknown>) => {
    const image = Object.fromEntries(Object.entries(props).filter(([name]) => !['lazy', 'placeholder', 'noteClassName'].includes(name)));
    return createElement('img', { ...image, loading: props.lazy === true ? 'lazy' : undefined });
  },
}));
