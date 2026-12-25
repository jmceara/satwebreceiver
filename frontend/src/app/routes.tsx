// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactElement } from 'react';
import { Navigate, useSearchParams, type RouteObject } from 'react-router';

import type { RouteHandle } from '../layout/pageMeta';
import { AppLayout } from './AppLayout';
import { ModulePage } from './ModulePage';
import { PermissionGate } from './NoPermissionPage';
import { AccountPage } from '../modules/account/AccountPage';
import { AdministrationPage } from '../modules/administration/AdministrationPage';
import { AntennaAlignmentPage } from '../modules/antenna-alignment/AntennaAlignmentPage';
import { ConfigurationPage } from '../modules/configuration/ConfigurationPage';
import { DashboardPage } from '../modules/dashboard/DashboardPage';
import { ImageAnimationPage } from '../modules/image-animation/ImageAnimationPage';
import { ImageGalleryPage } from '../modules/image-gallery/ImageGalleryPage';
import { LatestImagesPage } from '../modules/latest-images/LatestImagesPage';
import { ImageComparisonPage } from '../modules/image-comparison/ImageComparisonPage';
import { IDENTIFIER } from '../modules/image-enhancement/address';
import { ImageEnhancementPage } from '../modules/image-enhancement/ImageEnhancementPage';
import { galleryParams } from '../modules/image-gallery/galleryView';
import { GALLERY_PATH, ImageViewerPage } from '../modules/image-viewer/ImageViewerPage';
import { PipelineManagerPage } from '../modules/pipeline-manager/PipelineManagerPage';
import { RetentionPoliciesPage } from '../modules/retention-policies/RetentionPoliciesPage';
import { EnhancedProductRulesPage } from '../modules/enhanced-product-rules/EnhancedProductRulesPage';
import { PluginManagerPage } from '../modules/plugin-manager/PluginManagerPage';
import { ProductCatalogPage } from '../modules/product-catalog/ProductCatalogPage';
import { ReceptionHistoryPage } from '../modules/reception-history/ReceptionHistoryPage';
import { TextSearchPage } from '../modules/text-search/TextSearchPage';
import { ReceptionQualityPage } from '../modules/reception-quality/ReceptionQualityPage';
import { AlertsPage } from '../modules/alerts/AlertsPage';
import { LogsPage } from '../modules/logs/LogsPage';
import { SystemMonitorPage } from '../modules/system-monitor/SystemMonitorPage';
import { SatelliteManagerPage } from '../modules/satellite-manager/SatelliteManagerPage';
import { SdrManagerPage } from '../modules/sdr-manager/SdrManagerPage';
import { SpectrumPage } from '../modules/spectrum/SpectrumPage';
import { ModeGate, useInterfaceMode } from '../shared/interfaceMode';
import { simpleRoutes } from '../simple/routes';
import { MODULES, type ModuleEntry } from './modules';
import { NotFoundPage } from './NotFoundPage';

/** The module a module without a menu item is reached from, by registry id. */
const PARENTS: Readonly<Record<string, string>> = { 'image-viewer': 'image-gallery', 'image-comparison': 'image-gallery' };
/** The parameters of the address that the link to the parent keeps (the gallery page and its size). */
const PARENT_PARAMETERS: readonly string[] = ['page', 'size'];

/** Page metadata of a module, derived from its registry entry: title and breadcrumb. */
export function moduleHandle(module: ModuleEntry): RouteHandle {
  const home = MODULES.find((m) => m.path === '/');
  const parent = MODULES.find((m) => m.id === PARENTS[module.id]);
  const crumbs =
    home === undefined || home.id === module.id
      ? [{ labelKey: module.labelKey }]
      : [
          { labelKey: home.labelKey, to: home.path },
          // A module without a menu item is reached from another one: the trail goes back to it,
          // keeping the page of its list.
          ...(parent === undefined ? [] : [{ labelKey: parent.labelKey, to: parent.path, carry: PARENT_PARAMETERS }]),
          { labelKey: module.labelKey },
        ];
  return { page: { titleKey: module.labelKey, crumbs } };
}

/**
 * The Configuration screen. `?section=sdr&receiver=<id>`, the address of one receiver's configuration,
 * opens its Settings in Receivers (task 328, ADR-038 decision 8): the SDR section no longer edits
 * receivers. The Pipelines section no longer edits receptions either (task 330):
 * `?section=pipelines&new=reception` opens the *New reception* dialog of the Pipeline Manager in the
 * Advanced mode, and the simple Reception setup in the Simple mode; the address is read once.
 */
function ConfigurationRoute() {
  const [params] = useSearchParams();
  const { mode } = useInterfaceMode();
  const receiver = params.get('receiver');
  if (params.get('section') === 'sdr' && receiver !== null && receiver !== '') {
    return <Navigate to={`/sdr-manager/${encodeURIComponent(receiver)}/settings`} replace />;
  }
  if (params.get('section') === 'pipelines' && params.get('new') === 'reception' && mode === 'advanced') {
    return <Navigate to="/pipeline-manager?new=reception" replace />;
  }
  return (
    <ConfigurationPage
      // The search opens a section from the page itself: another section in the address starts the page at it.
      key={params.get('section') ?? ''}
      initialSection={params.get('section') ?? undefined}
      newReception={params.get('new') === 'reception'}
    />
  );
}

/**
 * Image Enhancement works on one image (`?product=<id>`) and has no menu item (task 271): an address without a valid
 * product, such as a bookmark of the old menu entry, opens the gallery, keeping the gallery parameters.
 */
function EnhancementRoute() {
  const [params] = useSearchParams();
  const product = params.get('product');
  if (product !== null && IDENTIFIER.test(product)) return <ImageEnhancementPage />;
  const back = galleryParams(params).toString();
  return <Navigate to={back === '' ? GALLERY_PATH : `${GALLERY_PATH}?${back}`} replace />;
}

/** The delivered screen of a module, by registry id; a module absent here shows the `Not Implemented` page. */
const SCREENS: Readonly<Record<string, () => ReactElement>> = {
  dashboard: () => <DashboardPage />,
  administration: () => <AdministrationPage />,
  configuration: () => <ConfigurationRoute />,
  'satellite-manager': () => <SatelliteManagerPage />,
  'antenna-alignment': () => <AntennaAlignmentPage />,
  'plugin-manager': () => <PluginManagerPage />,
  'pipeline-manager': () => <PipelineManagerPage />,
  'retention-policies': () => <RetentionPoliciesPage />,
  'enhanced-product-rules': () => <EnhancedProductRulesPage />,
  'latest-images': () => <LatestImagesPage />,
  'image-gallery': () => <ImageGalleryPage />,
  'image-viewer': () => <ImageViewerPage />,
  'image-comparison': () => <ImageComparisonPage />,
  'image-enhancement': () => <EnhancementRoute />,
  'image-animation': () => <ImageAnimationPage />,
  'product-catalog': () => <ProductCatalogPage />,
  'reception-history': () => <ReceptionHistoryPage />,
  'text-search': () => <TextSearchPage />,
  'reception-quality': () => <ReceptionQualityPage />,
  'system-monitor': () => <SystemMonitorPage />,
  logs: () => <LogsPage />,
  alerts: () => <AlertsPage />,
  'sdr-manager': () => <SdrManagerPage />,
  // The waterfall is fed by the same single subscription: it is on the screen of the analyzer.
  'spectrum-analyzer': () => <SpectrumPage />,
};

function moduleRoute(module: ModuleEntry): RouteObject {
  const screen = SCREENS[module.id];
  // An advanced module keeps its route in the Simple mode: its address opens it under a banner.
  const element = (
    <PermissionGate module={module}>
      <ModeGate mode={module.mode}>{screen === undefined ? <ModulePage module={module} /> : screen()}</ModeGate>
    </PermissionGate>
  );
  const handle = moduleHandle(module);
  // The dashboard is the index route of the layout; every other module has its own path. A collection
  // screen takes an optional item and section (ADR-038): `/<module>/<item>/<section>`; a module with
  // routed tabs takes the tab first (Amendment 2): `/<module>/<tab>/<item>/<section>`.
  if (module.path === '/') return { index: true, element, handle };
  const base = module.path.slice(1);
  const path = module.tabbed ? `${base}/:tab?/:item?/:section?` : module.collection ? `${base}/:item?/:section?` : base;
  return { path, element, handle };
}

/**
 * The Account page (task 173) is not a module: every signed-in user has one, and it is reached from
 * the account item of the menu, so it has no registry entry, no menu item and no permission.
 */
const accountHandle: RouteHandle = {
  page: {
    titleKey: 'pages.accountTitle',
    crumbs: [
      { labelKey: 'modules.dashboard', to: '/' },
      { labelKey: 'pages.accountTitle' },
    ],
  },
};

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
    children: [
      ...MODULES.map(moduleRoute),
      // The old menu entry of the waterfall (task 271): the same screen as the analyzer, so bookmarks keep working.
      { path: 'waterfall', element: <Navigate to="/spectrum-analyzer" replace /> },
      { path: 'account', element: <AccountPage />, handle: accountHandle },
      { path: '*', element: <NotFoundPage />, handle: notFoundHandle }],
  },
  // The Simple mode in its own frame (ADR-046): opened by its address until task 445 makes it what the mode shows.
  simpleRoutes,
];
