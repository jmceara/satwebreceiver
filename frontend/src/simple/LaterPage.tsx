// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { useI18n } from '../i18n/useI18n';
import { SimpleIcon } from './icons';

/** *Images* and *Antenna* until tasks 441 and 442 deliver them: they say so and lead to the screen that does it today. */
export function LaterPage({ screen }: { readonly screen: 'images' | 'antenna' }) {
  const { t } = useI18n();
  return (
    <div className="sm-later">
      <div className="sm-later-state">
        <SimpleIcon name={screen} />
        <h1 tabIndex={-1}>{t(`simpleApp.${screen}`)}</h1>
        <p>
          <b>{t('simpleApp.later.title')}</b>
        </p>
        <p>{t(`simpleApp.later.${screen}`)}</p>
      </div>
      <Link className="sm-btn" to={screen === 'images' ? '/image-gallery' : '/antenna-alignment'}>
        <SimpleIcon name={screen} />
        <span>{t(`simpleApp.later.${screen}Link`)}</span>
      </Link>
    </div>
  );
}
