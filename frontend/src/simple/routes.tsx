// SPDX-License-Identifier: GPL-3.0-or-later

import { lazy, Suspense } from 'react';
import type { RouteObject } from 'react-router';

import { SIMPLE_HOME } from './place';

// The frame and its screens are one file of their own, loaded when an address of the Simple mode is opened.
const SimpleApp = lazy(() => import('./screens').then((module) => ({ default: module.SimpleApp })));
const LaterPage = lazy(() => import('./screens').then((module) => ({ default: module.LaterPage })));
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
    { index: true, element: <LaterPage screen="images" /> },
    { path: 'antenna', element: <LaterPage screen="antenna" /> },
    { path: 'setup', element: <FirstRunPage /> },
    { path: 'settings', element: <SettingsPage /> },
  ],
};
