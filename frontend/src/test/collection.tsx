// SPDX-License-Identifier: GPL-3.0-or-later

import { render } from '@testing-library/react';
import type { ReactElement } from 'react';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router';

import type { Language } from '../i18n/language';
import { DetailBody, ItemAlert, StateMark, type GroupNavigation, type ScreenDescription } from '../shared/collection';
import { CollectionScreen } from '../shared/collection/CollectionScreen';
import type { InterfaceMode } from '../shared/interfaceMode';
import { LAYOUT_STYLE_KEY, type LayoutStyleChoice } from '../shared/layoutStyle';
import { TestProviders } from './providers';

export interface DescriptionOptions {
  readonly mode?: InterfaceMode | undefined;
  readonly language?: Language | undefined;
  readonly navigation?: GroupNavigation | undefined;
  readonly onDirtyChange?: ((dirty: boolean) => void) | undefined;
}

/**
 * Every item of a description with its header, alert, actions and each section through the detail
 * body, with no layout style around them. The styles are rendered by the shells' own helper.
 */
export function DescriptionView({ description, navigation, onDirtyChange }: { readonly description: ScreenDescription } & DescriptionOptions) {
  return (
    <main>
      <h1>{description.title}</h1>
      <p>{description.purpose}</p>
      {description.items.map((item) => (
        <article key={item.id} aria-label={item.name}>
          <h2>{item.name}</h2>
          <StateMark state={item.state} word />
          {item.tag !== undefined && <span>{item.tag}</span>}
          <p>{item.description}</p>
          {item.alert !== undefined && <ItemAlert alert={item.alert} />}
          {item.actions?.map((action) => (
            <button key={action.id} type="button" onClick={action.onAct}>
              {action.label}
            </button>
          ))}
          {item.sections.map((section) => (
            <section key={section.id} aria-label={`${item.name}: ${section.label}`}>
              <h2>{section.label}</h2>
              <DetailBody section={section} navigation={navigation} onDirtyChange={onDirtyChange} />
            </section>
          ))}
        </article>
      ))}
    </main>
  );
}

/** Renders a description fixture inside the application providers and a router. */
export function renderDescription(description: ScreenDescription, options: DescriptionOptions = {}) {
  return render(
    <MemoryRouter>
      <TestProviders mode={options.mode} language={options.language}>
        <DescriptionView description={description} {...options} />
      </TestProviders>
    </MemoryRouter>,
  );
}

export interface StyleOptions {
  /** The choice stored in the browser; `auto` follows the simulated window width. */
  readonly style?: LayoutStyleChoice | undefined;
  /** The address to start at; the module's list by default. */
  readonly path?: string | undefined;
  readonly mode?: InterfaceMode | undefined;
  readonly language?: Language | undefined;
}

/**
 * Renders a collection screen element at `/<module>/:item?/:section?` in a data router (the
 * unsaved-changes prompt needs one) with the layout style chosen by hand. Any other address shows
 * the text *Elsewhere*. Returns the router, so a test can go back or read the address.
 */
export function renderCollectionScreen(element: ReactElement, module: string, options: StyleOptions = {}) {
  window.localStorage.setItem(LAYOUT_STYLE_KEY, options.style ?? 'list-detail');
  const router = createMemoryRouter(
    [
      { path: `/${module}/:item?/:section?`, element },
      { path: '*', element: <p>Elsewhere</p> },
    ],
    { initialEntries: [options.path ?? `/${module}`] },
  );
  const view = render(
    <TestProviders mode={options.mode} language={options.language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  return { router, ...view };
}

/** A screen description drawn by `CollectionScreen` in a given style (task 325). */
export function renderDescriptionInStyle(description: ScreenDescription, options: StyleOptions = {}) {
  return renderCollectionScreen(<CollectionScreen description={description} />, description.module, options);
}
