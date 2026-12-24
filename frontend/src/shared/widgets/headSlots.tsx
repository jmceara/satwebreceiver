// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

/** The places beside the title of a widget box: `suffix` right after it (a unit), `extras` at the end of the row (a link, buttons). */
export interface HeadSlots {
  readonly suffix: HTMLElement | null;
  readonly extras: HTMLElement | null;
}

export const HeadSlotsContext = createContext<HeadSlots | null>(null);

/** Draws `children` in the title row of the box that holds the widget; where it stands when the widget is drawn alone. */
export function WidgetHead({ place, children }: { readonly place: keyof HeadSlots; readonly children: ReactNode }) {
  const slots = useContext(HeadSlotsContext);
  if (slots === null) return <>{children}</>;
  const target = slots[place];
  return target === null ? null : createPortal(children, target);
}
