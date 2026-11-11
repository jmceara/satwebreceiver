// SPDX-License-Identifier: GPL-3.0-or-later

import { createBrowserRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';

import { routes } from './routes';

// Path-based routes (no fragments); the server falls back to index.html for them (task 024).
const router = createBrowserRouter(routes);

export function App() {
  return <RouterProvider router={router} />;
}
