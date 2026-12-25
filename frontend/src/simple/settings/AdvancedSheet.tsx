// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';
import { useInterfaceMode } from '../../shared/interfaceMode';
import { SimpleSheet } from '../SimpleSheet';

/** The question before the Advanced mode; the frame then opens the full interface where it was left. */
export function AdvancedSheet({ onClose }: { readonly onClose: () => void }) {
  const { t } = useI18n();
  const { setMode } = useInterfaceMode();
  return (
    <SimpleSheet
      title={t('simpleApp.advanced.confirmTitle')}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="sm-btn" onClick={onClose}>
            {t('simpleApp.advanced.stay')}
          </button>
          <button
            type="button"
            className="sm-btn sm-primary"
            onClick={() => {
              setMode('advanced');
            }}
          >
            {t('simpleApp.advanced.turnOn')}
          </button>
        </>
      }
    >
      <p>{t('simpleApp.advanced.confirmText')}</p>
    </SimpleSheet>
  );
}
