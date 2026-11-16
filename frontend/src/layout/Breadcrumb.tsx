// SPDX-License-Identifier: GPL-3.0-or-later

import { Link, useSearchParams } from 'react-router';

import { useI18n } from '../i18n/useI18n';
import type { Crumb } from './pageMeta';

/** The address a step links to, with the parameters of the current address it keeps. */
function addressOf(crumb: Crumb, current: URLSearchParams): string | undefined {
  if (crumb.to === undefined) return undefined;
  const kept = new URLSearchParams();
  for (const name of crumb.carry ?? []) {
    const value = current.get(name);
    if (value !== null) kept.set(name, value);
  }
  const search = kept.toString();
  return search === '' ? crumb.to : `${crumb.to}?${search}`;
}

export function Breadcrumb({ crumbs }: { readonly crumbs: readonly Crumb[] }) {
  const { t } = useI18n();
  const [params] = useSearchParams();
  return (
    <nav aria-label={t('layout.breadcrumb')}>
      <ol className="crumbs">
        {crumbs.map((crumb, index) => {
          const last = index === crumbs.length - 1;
          const label = t(crumb.labelKey);
          return (
            <li key={crumb.labelKey}>
              {last || crumb.to === undefined ? (
                <span aria-current={last ? 'page' : undefined}>{label}</span>
              ) : (
                <Link to={addressOf(crumb, params) ?? crumb.to}>{label}</Link>
              )}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
