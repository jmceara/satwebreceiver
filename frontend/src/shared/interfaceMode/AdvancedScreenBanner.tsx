// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { useI18n } from '../../i18n/useI18n';
import type { InterfaceMode } from './interfaceMode';
import { panelShown, type PanelId } from './registry';
import { useInterfaceMode } from './useInterfaceMode';

/**
 * The one-line notice above an advanced screen opened in the Simple mode (from its address or a
 * link). The screen is not removed nor redirected: it works as in the Advanced mode, and the button
 * turns that mode on.
 */
export function AdvancedScreenBanner() {
  const { t } = useI18n();
  const { setMode } = useInterfaceMode();
  return (
    <div className="advanced-banner">
      <Alert tone="info" title={t('interfaceMode.bannerTitle')}>
        <p>{t('interfaceMode.bannerText')}</p>
        <Button
          variant="secondary"
          onClick={() => {
            setMode('advanced');
          }}
        >
          {t('interfaceMode.turnOn')}
        </Button>
      </Alert>
    </div>
  );
}

/** A screen of the given mode: in the Simple mode an advanced one is shown under the banner. */
export function ModeGate({ mode, children }: { readonly mode: InterfaceMode; readonly children: ReactNode }) {
  const { mode: current } = useInterfaceMode();
  return (
    <>
      {mode === 'advanced' && current === 'simple' && <AdvancedScreenBanner />}
      {children}
    </>
  );
}

/**
 * A panel of a simple screen, shown when the mode registry says the current mode shows it. When it
 * is hidden, an optional `hint` says where it is, so nothing disappears without a word.
 */
export function AdvancedOnly({
  panel,
  children,
  hint,
}: {
  /** The panel's entry in `PANEL_MODES`: the registry, not the screen, decides. */
  readonly panel: PanelId;
  readonly children: ReactNode;
  readonly hint?: string | undefined;
}) {
  const { mode } = useInterfaceMode();
  if (panelShown(mode, panel)) return <>{children}</>;
  return hint === undefined ? null : <p className="field-help advanced-hint">{hint}</p>;
}
