// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext, type ReactNode } from 'react';

import type { Permission } from './permissionCatalog';

import { PERMISSIONS } from './permissionCatalog';

export { PERMISSIONS, type Permission } from './permissionCatalog';

/**
 * What the server grants while authentication is not active: everything (local use before the
 * first account, on loopback only). It is the default outside a provider, so a screen rendered
 * alone behaves as on such a server; the application always provides the set the server sent.
 */
const UNRESTRICTED: ReadonlySet<string> = new Set<string>(PERMISSIONS);

const PermissionsContext = createContext<ReadonlySet<string>>(UNRESTRICTED);

/**
 * The single place the permissions of the user come from: `SessionProvider` fills it with the set
 * of the session answer (task 117). Hiding what the user may not use is convenience only; the
 * server refuses it anyway.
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

/** Whether the user holds `permission`. */
export function useCan(permission: Permission): boolean {
  return usePermissions().has(permission);
}

/** Renders its children only when the user holds `permission`: a control the user cannot use is not rendered. */
export function Can({ permission, children }: { readonly permission: Permission; readonly children: ReactNode }) {
  return useCan(permission) ? <>{children}</> : null;
}
