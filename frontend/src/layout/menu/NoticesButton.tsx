// SPDX-License-Identifier: GPL-3.0-or-later


import { useRef, useState } from 'react';
import { Link } from 'react-router';

import { api, socket } from '../../api';
import { useCan } from '../../app/permissions';
import { Icon } from '../../components/Icon';
import { BellIcon } from '../../components/stationIcons';
import { cx } from '../../components/cx';
import { useI18n } from '../../i18n/useI18n';
import { NoticeList, type NoticeServices } from '../../modules/alerts/NoticeList';
import { useWaitingAlerts } from './menuContext';
import { Popover } from './Popover';

const APPLICATION_SERVICES: NoticeServices = { api, socket };

/** The bell of the top bar: how many alerts wait, and a panel with the last ones. */
export function NoticesButton({ services = APPLICATION_SERVICES }: { readonly services?: NoticeServices }) {
  const { t, formatNumber } = useI18n();
  const allowed = useCan('alerts.view');
  const waiting = useWaitingAlerts();
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  if (!allowed) return null;
  const count = waiting?.count ?? 0;
  const severity = waiting?.severity ?? null;
  const label =
    waiting?.unavailable === true
      ? t('alerts.indicator.unavailable')
      : severity === null
        ? t('alerts.indicator.none')
        : t('alerts.indicator.waiting', { count: formatNumber(count), severity: t(`alerts.severity.${severity}`) });
  return (
    <>
      <button
        ref={button}
        type="button"
        className={cx('topbar-button alert-indicator', severity ?? 'none', waiting?.unavailable === true && 'unavailable')}
        aria-expanded={open}
        title={label}
        onClick={() => {
          setOpen(!open);
        }}
      >
        <Icon icon={BellIcon} />
        {count > 0 && (
          <span className="alert-indicator-count" aria-hidden="true">
            {formatNumber(count)}
          </span>
        )}
        <span className="visually-hidden" role="status">
          {label}
        </span>
      </button>
      {open && (
        <Popover
          anchor={button}
          label={t('widgets.types.notices.title')}
          onClose={() => {
            setOpen(false);
          }}
        >
          <div className="menu-popover-head">
            <h2>{t('widgets.types.notices.title')}</h2>
            <Link className="widget-link" to="/alerts">
              {t('notices.open')}
            </Link>
          </div>
          <NoticeList services={services} />
        </Popover>
      )}
    </>
  );
}
