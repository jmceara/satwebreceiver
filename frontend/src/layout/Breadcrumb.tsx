// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { useI18n } from '../i18n/useI18n';
import type { Crumb } from './pageMeta';

export function Breadcrumb({ crumbs }: { readonly crumbs: readonly Crumb[] }) {
  const { t } = useI18n();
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
                <Link to={crumb.to}>{label}</Link>
              )}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
