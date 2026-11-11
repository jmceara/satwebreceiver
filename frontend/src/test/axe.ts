// SPDX-License-Identifier: GPL-3.0-or-later

import axe from 'axe-core';

/**
 * Runs the automated accessibility rules on a rendered element and returns the violations.
 * Component tests assert that the list is empty. Automated rules do not replace the manual
 * keyboard and screen reader checks (docs/frontend/design-system.md).
 */
export async function accessibilityViolations(element: Element): Promise<axe.Result[]> {
  const result = await axe.run(element, {
    rules: {
      'color-contrast': { enabled: false },
      // Page-level rule: a component under test is not a whole page with landmarks.
      region: { enabled: false },
    },
  });
  return result.violations;
}
