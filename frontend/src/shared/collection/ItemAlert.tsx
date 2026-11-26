// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { Alert } from '../../components/Alert';
import type { ItemAlertDescription } from './types';

/** The alert of an item, under its header in every style, with an optional link to another item's address. */
export function ItemAlert({ alert }: { readonly alert: ItemAlertDescription }) {
  return (
    <Alert tone={alert.tone} title={alert.title}>
      <span>{alert.text}</span>
      {alert.link !== undefined && (
        <>
          {' '}
          <Link className="item-alert-link" to={alert.link.to}>
            {alert.link.label}
          </Link>
        </>
      )}
    </Alert>
  );
}
