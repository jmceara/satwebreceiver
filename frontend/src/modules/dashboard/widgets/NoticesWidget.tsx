// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { useI18n } from '../../../i18n/useI18n';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { NoticeList } from '../../alerts/NoticeList';
import { useWidgetServices } from './services';

/** The alerts that wait for someone, with the way to all of them in the head of the card. */
export default function NoticesWidget() {
  const { t } = useI18n();
  const { content } = useWidgetServices();
  return (
    <>
      <WidgetHead place="extras">
        <Link className="widget-link" to="/alerts">
          {t('notices.open')}
        </Link>
      </WidgetHead>
      <NoticeList services={content} />
    </>
  );
}
