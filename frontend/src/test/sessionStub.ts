// SPDX-License-Identifier: GPL-3.0-or-later

import { vi } from 'vitest';

/** The members of the session context that tests of other behaviour do not use (task 173). */
export function sessionExtras() {
  return { setup: null, setupAdministrator: vi.fn(), changePassword: vi.fn() };
}

/** The members of the session client that tests of other behaviour do not use (task 173). */
export function clientExtras() {
  return { setupAdministrator: vi.fn(), changePassword: vi.fn() };
}
