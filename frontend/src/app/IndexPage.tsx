// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';
import { PageHeader } from '../layout/PageHeader';

/** Index page until the menu task adds the module routes: only its page header. */
export function IndexPage() {
  const { t } = useI18n();
  return <PageHeader title={t('modules.dashboard')} />;
}
