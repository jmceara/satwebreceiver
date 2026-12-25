// SPDX-License-Identifier: GPL-3.0-or-later

import { lazy, Suspense } from 'react';
import type { RouteObject } from 'react-router';

import { SIMPLE_HOME } from './place';

// The frame and its screens are one file of their own, loaded when an address of the Simple mode is opened.
const SimpleApp = lazy(() => import('./screens').then((module) => ({ default: module.SimpleApp })));
const FirstPicturePage = lazy(() => import('./screens').then((module) => ({ default: module.FirstPicturePage })));
const ImagesPage = lazy(() => import('./screens').then((module) => ({ default: module.ImagesPage })));
const AlignPage = lazy(() => import('./screens').then((module) => ({ default: module.AlignPage })));
const AntennaPage = lazy(() => import('./screens').then((module) => ({ default: module.AntennaPage })));
const PhonePage = lazy(() => import('./screens').then((module) => ({ default: module.PhonePage })));
const FirstRunPage = lazy(() => import('./screens').then((module) => ({ default: module.FirstRunPage })));
const SettingsPage = lazy(() => import('./screens').then((module) => ({ default: module.SettingsPage })));

/** The addresses of the Simple mode (ADR-046): the three screens, inside their own frame. */
export const simpleRoutes: RouteObject = {
  path: SIMPLE_HOME.slice(1),
  element: (
    <Suspense fallback={null}>
      <SimpleApp />
    </Suspense>
  ),
  children: [
    { index: true, element: <ImagesPage /> },
    { path: 'antenna', element: <AntennaPage /> },
    { path: 'antenna/align', element: <AlignPage /> },
    { path: 'antenna/phone', element: <PhonePage /> },
    { path: 'first-picture', element: <FirstPicturePage /> },
    { path: 'setup', element: <FirstRunPage /> },
    { path: 'settings', element: <SettingsPage /> },
  ],
};
