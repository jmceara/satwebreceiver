// SPDX-License-Identifier: GPL-3.0-or-later

import '@testing-library/jest-dom/vitest';

import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

// jsdom draws nothing: a canvas has no context, which the plot handles (tests of drawing pass a recording one).
HTMLCanvasElement.prototype.getContext = () => null;

afterEach(() => {
  cleanup();
});
