// SPDX-License-Identifier: GPL-3.0-or-later

import { useContext, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

import { useCan } from '../../app/permissions';
import { ActionsHostContext } from './actionsHost';

/**
 * The buttons of a section form. On the Configuration page they are moved to the Save bar at the end
 * of the card (the buttons name their form with the `form` attribute, so they still submit it);
 * anywhere else they stay after the form.
 */
export function FormActions({ children }: { readonly children: ReactNode }) {
  const host = useContext(ActionsHostContext);
  const canChange = useCan('config.change');
  if (!canChange) return null;
  const bar = <div className="form-actions">{children}</div>;
  return host === null ? bar : createPortal(bar, host);
}
