// SPDX-License-Identifier: GPL-3.0-or-later

import type { RouteObject } from 'react-router';

import type { RouteHandle } from '../layout/pageMeta';
import { AppLayout } from './AppLayout';
import { ModulePage } from './ModulePage';
import { MODULES, type ModuleEntry } from './modules';
import { NotFoundPage } from './NotFoundPage';

/** Page metadata of a module, derived from its registry entry: title and breadcrumb. */
export function moduleHandle(module: ModuleEntry): RouteHandle {
  const home = MODULES.find((m) => m.path === '/');
  const crumbs =
    home === undefined || home.id === module.id
      ? [{ labelKey: module.labelKey }]
      : [{ labelKey: home.labelKey, to: home.path }, { labelKey: module.labelKey }];
  return { page: { titleKey: module.labelKey, crumbs } };
}

function moduleRoute(module: ModuleEntry): RouteObject {
  const element = <ModulePage module={module} />;
  const handle = moduleHandle(module);
  // The dashboard is the index route of the layout; every other module has its own path.
  return module.path === '/' ? { index: true, element, handle } : { path: module.path.slice(1), element, handle };
}

const notFoundHandle: RouteHandle = {
  page: { titleKey: 'pages.notFoundTitle', crumbs: [{ labelKey: 'pages.notFoundTitle' }] },
};

/**
 * Routes of the application, generated from the module registry: one route per module and a "not
 * found" page inside the shell for any other path.
 */
export const routes: RouteObject[] = [
  {
    element: <AppLayout />,
    children: [...MODULES.map(moduleRoute), { path: '*', element: <NotFoundPage />, handle: notFoundHandle }],
  },
];
