// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { useI18n } from '../i18n/useI18n';
import { SimpleIcon } from './icons';

/** *Images* until task 442 delivers it: it says so and leads to the screen that does it today. */
export function LaterPage() {
  const { t } = useI18n();
  return (
    <div className="sm-later">
      <div className="sm-later-state">
        <SimpleIcon name="images" />
        <h1 tabIndex={-1}>{t('simpleApp.images')}</h1>
        <p>
          <b>{t('simpleApp.later.title')}</b>
        </p>
        <p>{t('simpleApp.later.images')}</p>
      </div>
      <Link className="sm-btn" to="/image-gallery">
        <SimpleIcon name="images" />
        <span>{t('simpleApp.later.imagesLink')}</span>
      </Link>
    </div>
  );
}
