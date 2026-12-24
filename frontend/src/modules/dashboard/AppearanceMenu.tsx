// SPDX-License-Identifier: GPL-3.0-or-later

import { Palette } from 'lucide-react';
import { useId, useState } from 'react';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { useOptionalPreferencesService } from '../../shared/preferences';
import { ChoiceField } from '../configuration/InterfacePreferencesPicker';

/**
 * The choice of dashboard style, theme and density from the dashboard header (task 410). It is the same control as *Configuration →
 * General → My interface*, with the same values and the same saving. Nothing is drawn where there is no preference service.
 */
export function AppearanceMenu() {
  const service = useOptionalPreferencesService();
  if (service === null) return null;
  return <Menu />;
}

function Menu() {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const panelId = useId();
  return (
    <div className="appearance">
      <Button
        aria-label={t('dashboardHeader.appearance')}
        title={t('dashboardHeader.appearance')}
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => {
          setOpen((current) => !current);
        }}
      >
        <Icon icon={Palette} />
      </Button>
      {open && (
        <div id={panelId} className="appearance-panel" role="group" aria-label={t('dashboardHeader.appearance')}>
          <ChoiceField choiceKey="dashboardStyle" help={false} />
          <ChoiceField choiceKey="theme" help={false} />
          <ChoiceField choiceKey="density" help={false} />
        </div>
      )}
    </div>
  );
}
