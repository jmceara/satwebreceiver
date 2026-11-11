// SPDX-License-Identifier: GPL-3.0-or-later

import type { RouteObject } from 'react-router';

import type { RouteHandle } from '../layout/pageMeta';
import { AppLayout } from './AppLayout';
import { IndexPage } from './IndexPage';

const indexHandle: RouteHandle = {
  page: { titleKey: 'modules.dashboard', crumbs: [{ labelKey: 'modules.dashboard' }] },
};

/**
 * Routes of the application: the layout route wraps every page. A page provides its title and
 * breadcrumb through `handle.page`. The module routes are added by the menu task.
 */
export const routes: RouteObject[] = [
  {
    element: <AppLayout />,
    children: [{ index: true, element: <IndexPage />, handle: indexHandle }],
  },
];
