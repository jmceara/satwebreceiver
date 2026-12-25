// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';
import { SimpleNote } from '../pieces';
import { SimpleSheet } from '../SimpleSheet';

/** The question before the power goes up the cable: leaving it off is the first answer. */
export function BiasSheet({ onClose, onTurnOn }: { readonly onClose: () => void; readonly onTurnOn: () => void }) {
  const { t } = useI18n();
  return (
    <SimpleSheet
      title={t('simpleApp.bias.confirmTitle')}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="sm-btn sm-primary" onClick={onClose}>
            {t('simpleApp.bias.leaveOff')}
          </button>
          <button
            type="button"
            className="sm-btn"
            onClick={() => {
              onClose();
              onTurnOn();
            }}
          >
            {t('simpleApp.bias.turnOn')}
          </button>
        </>
      }
    >
      <SimpleNote tone="warn" icon="warning" title={t('simpleApp.bias.dangerTitle')}>
        {t('simpleApp.bias.dangerText')}
      </SimpleNote>
      <p>{t('simpleApp.bias.manual')}</p>
    </SimpleSheet>
  );
}
