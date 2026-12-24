// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext, useState, type ComponentProps } from 'react';
import { createMemoryRouter, RouterProvider } from 'react-router';

import { AntennaAlignmentPage } from '../modules/antenna-alignment/AntennaAlignmentPage';
import { InterfaceModeProvider, type InterfaceMode } from '../shared/interfaceMode';

type PageProps = ComponentProps<typeof AntennaAlignmentPage>;

const PropsContext = createContext<PageProps>({});

function RoutedPage() {
  return <AntennaAlignmentPage {...useContext(PropsContext)} />;
}

type Router = ReturnType<typeof createMemoryRouter>;

/** The router of the last module rendered by `AlignmentInRoute`, so a test can read the address or go back. */
export const alignmentRouter: { current: Router | null } = { current: null };

/**
 * The Antenna Alignment module at its route of the application, `/antenna-alignment/:tab?/:item?/:section?`
 * (ADR-038 Amendment 2), in a data router (the unsaved-changes prompt of the Satellite tab needs one). It
 * starts at `path`, in the Advanced mode (every tab listed) unless told otherwise; new props reach the page without a new router. Any other address shows *Elsewhere*.
 */
export function AlignmentInRoute({
  path = '/antenna-alignment',
  mode = 'advanced',
  ...props
}: PageProps & { readonly path?: string | undefined; readonly mode?: InterfaceMode }) {
  const [router] = useState(() => {
    const created = createMemoryRouter(
      [
        { path: '/antenna-alignment/:tab?/:item?/:section?', element: <RoutedPage /> },
        { path: '*', element: <p>Elsewhere</p> },
      ],
      { initialEntries: [path] },
    );
    alignmentRouter.current = created;
    return created;
  });
  return (
    <InterfaceModeProvider initialMode={mode}>
      <PropsContext.Provider value={props}>
        <RouterProvider router={router} />
      </PropsContext.Provider>
    </InterfaceModeProvider>
  );
}
