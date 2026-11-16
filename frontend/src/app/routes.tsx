// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactElement } from 'react';
import { useSearchParams, type RouteObject } from 'react-router';

import type { RouteHandle } from '../layout/pageMeta';
import { AppLayout } from './AppLayout';
import { ModulePage } from './ModulePage';
import { ConfigurationPage } from '../modules/configuration/ConfigurationPage';
import { DashboardPage } from '../modules/dashboard/DashboardPage';
import { ImageGalleryPage } from '../modules/image-gallery/ImageGalleryPage';
import { PipelineManagerPage } from '../modules/pipeline-manager/PipelineManagerPage';
import { PluginManagerPage } from '../modules/plugin-manager/PluginManagerPage';
import { SatelliteManagerPage } from '../modules/satellite-manager/SatelliteManagerPage';
import { SpectrumPage } from '../modules/spectrum/SpectrumPage';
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

/**
 * The Configuration screen. `?section=pipelines&new=reception` opens the form of a new pipeline
 * instance (the "New reception" action of the Pipeline Manager); the address is read once, on arrival.
 */
function ConfigurationRoute() {
  const [params] = useSearchParams();
  return (
    <ConfigurationPage
      initialSection={params.get('section') ?? undefined}
      newReception={params.get('new') === 'reception'}
    />
  );
}

const WATERFALL_VIEW = 'waterfall';

/** The delivered screen of a module, by registry id; a module absent here shows the `Not Implemented` page. */
const SCREENS: Readonly<Record<string, () => ReactElement>> = {
  dashboard: () => <DashboardPage />,
  configuration: () => <ConfigurationRoute />,
  'satellite-manager': () => <SatelliteManagerPage />,
  'plugin-manager': () => <PluginManagerPage />,
  'pipeline-manager': () => <PipelineManagerPage />,
  'image-gallery': () => <ImageGalleryPage />,
  'spectrum-analyzer': () => <SpectrumPage />,
  // The waterfall is fed by the same single subscription: it shares the screen of the analyzer.
  waterfall: () => <SpectrumPage title={WATERFALL_VIEW} />,
};

function moduleRoute(module: ModuleEntry): RouteObject {
  const screen = SCREENS[module.id];
  const element = screen === undefined ? <ModulePage module={module} /> : screen();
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
