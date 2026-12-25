// SPDX-License-Identifier: GPL-3.0-or-later

import { Languages } from 'lucide-react';
import { useEffect, useId, useState, type ChangeEvent } from 'react';

import { api } from '../api';
import { Icon } from '../components/Icon';
import { isLanguage, LANGUAGE_NAMES, LANGUAGES } from '../i18n/language';
import { useI18n } from '../i18n/useI18n';
import { AccountItem } from './AccountItem';
import { VersionLink } from './VersionLink';

/** Application version, injected at build time from the version of the repository (`package.json`). */
const VERSION = __APP_VERSION__;

/** Footer of the menu: account and sign out (while signed in), language selector and version. */
export function RailFooter({ collapsed }: { readonly collapsed: boolean }) {
  const { t, language, setLanguage } = useI18n();
  const selectId = useId();
  // The build number comes from the running backend; until it answers (or when it cannot) only MAJOR.MINOR.PATCH shows.
  const [build, setBuild] = useState<number | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    api
      .getSystemInfo({ signal: controller.signal })
      .then((info) => {
        setBuild(info.build.number);
      })
      .catch(() => undefined);
    return () => {
      controller.abort();
    };
  }, []);

  const version = t('layout.version', { version: build === null ? VERSION : `${VERSION}.${String(build)}` });

  function onLanguage(event: ChangeEvent<HTMLSelectElement>) {
    if (isLanguage(event.target.value)) setLanguage(event.target.value);
  }

  return (
    <div className="rail-foot">
      <AccountItem collapsed={collapsed} />
      <div className="lang-row" title={collapsed ? t('layout.language') : undefined}>
        <span className="nav-icon accent-info">
          <Icon icon={Languages} />
        </span>
        <label className="visually-hidden" htmlFor={selectId}>
          {t('layout.language')}
        </label>
        <select id={selectId} value={language} onChange={onLanguage}>
          {LANGUAGES.map((option) => (
            <option key={option} value={option} lang={option}>
              {LANGUAGE_NAMES[option]}
            </option>
          ))}
        </select>
      </div>
      <div className="version-chip">
        {collapsed ? version : <VersionLink version={version} />}
      </div>
    </div>
  );
}
