// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext, type ReactNode } from 'react';

const NONE: ReadonlySet<string> = new Set<string>();

const PermissionsContext = createContext<ReadonlySet<string>>(NONE);

/**
 * The single place the permissions of the user come from. Authorization (task 117) fills it; until
 * then nobody is signed in and no permission is granted, which is the default. It never pretends
 * that a user exists.
 */
export function PermissionsProvider({
  granted,
  children,
}: {
  readonly granted: ReadonlySet<string>;
  readonly children: ReactNode;
}) {
  return <PermissionsContext.Provider value={granted}>{children}</PermissionsContext.Provider>;
}

export function usePermissions(): ReadonlySet<string> {
  return useContext(PermissionsContext);
}
