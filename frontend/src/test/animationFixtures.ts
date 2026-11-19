// SPDX-License-Identifier: GPL-3.0-or-later

import type { CompositionCapabilities } from '../api/types';

/**
 * The composition part of `GET /api/v1/animations/capabilities` (the backend contract tests are
 * crates/swr-api/tests/animations.rs): synthetic values of its shape, for the tests of the screens.
 */
export const COMPOSITION_CAPABILITIES: CompositionCapabilities = {
  layouts: [
    { id: 'side', panels: 2 },
    { id: 'grid2x2', panels: 4 },
    { id: 'grid3x3', panels: 9 },
  ],
  transitionStyles: ['crossfade', 'wipe'],
  sheetFormats: ['png', 'jpeg'],
  maxPanels: 9,
  holdMs: { min: 0, max: 5000 },
  transitionMs: { min: 100, max: 5000 },
  defaultHoldMs: 800,
  defaultTransitionMs: 1000,
  maxSide: { min: 128, max: 1024 },
  maxOutputFrames: 900,
  toleranceSeconds: 60,
};
