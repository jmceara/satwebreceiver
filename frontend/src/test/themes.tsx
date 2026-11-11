// SPDX-License-Identifier: GPL-3.0-or-later

import { render } from '@testing-library/react';
import type { ReactElement } from 'react';
import { expect } from 'vitest';

import { accessibilityViolations } from './axe';

/**
 * Renders the element once per theme and asserts that the automated accessibility rules find no
 * violation. Dialogs render in a portal, so the whole body is analysed.
 */
export async function expectAccessibleInBothThemes(ui: ReactElement): Promise<void> {
  for (const theme of ['light', 'dark'] as const) {
    document.documentElement.dataset.theme = theme;
    const { unmount } = render(ui);
    expect(await accessibilityViolations(document.body), theme).toEqual([]);
    unmount();
  }
  delete document.documentElement.dataset.theme;
}
