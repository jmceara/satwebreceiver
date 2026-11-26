// SPDX-License-Identifier: GPL-3.0-or-later

import { render } from '@testing-library/react';
import { MemoryRouter } from 'react-router';

import type { Language } from '../i18n/language';
import { DetailBody, ItemAlert, StateMark, type GroupNavigation, type ScreenDescription } from '../shared/collection';
import type { InterfaceMode } from '../shared/interfaceMode';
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
