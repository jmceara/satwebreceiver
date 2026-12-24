// SPDX-License-Identifier: GPL-3.0-or-later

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
