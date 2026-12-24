// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';
import type { InterfaceMode } from '../../shared/interfaceMode';
import { useMenu } from './menuContext';

const MODES: readonly InterfaceMode[] = ['simple', 'advanced'];

/** The two-state switch of the interface mode: the same stored choice as *Configuration → General* (ADR-026 as amended). */
export function ModeSwitch({ hint = false }: { readonly hint?: boolean }) {
  const { t } = useI18n();
  const { mode, changeMode, hiddenCount } = useMenu();
  return (
    <>
      <div className="menu-mode" role="group" aria-label={t('menu.mode')}>
        {MODES.map((value) => (
          <button
            key={value}
            type="button"
            aria-pressed={mode === value}
            onClick={() => {
              changeMode(value);
            }}
          >
            {t(`menu.${value}`)}
          </button>
        ))}
      </div>
      {hint && <p className="menu-hint">{mode === 'simple' && hiddenCount > 0 ? t('menu.moreScreens', { count: hiddenCount }) : t('menu.allScreens')}</p>}
    </>
  );
}
