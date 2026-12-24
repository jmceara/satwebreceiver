// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';

import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import type { TranslationKey } from '../../i18n/catalog';
import { CHOICES, DRAWN_STYLES, type DashboardStyle, useOptionalPreferencesService, type ChoiceKey, type PreferencesStatus } from '../../shared/preferences';
import { useUiPreferences } from '../../shared/preferences';

const STATUS_KEY: Record<PreferencesStatus, TranslationKey> = {
  local: 'preferences.status.local',
  synced: 'preferences.status.synced',
  pending: 'preferences.status.pending',
  offline: 'preferences.status.offline',
  rejected: 'preferences.status.rejected',
  conflict: 'preferences.status.conflict',
};

const LABEL_KEY: Record<ChoiceKey, TranslationKey> = {
  dashboardStyle: 'preferences.dashboardStyle.label',
  theme: 'preferences.theme.label',
  density: 'preferences.density.label',
  menuVariant: 'preferences.menuVariant.label',
};

const HELP_KEY: Record<ChoiceKey, TranslationKey> = {
  dashboardStyle: 'preferences.dashboardStyle.help',
  theme: 'preferences.theme.help',
  density: 'preferences.density.help',
  menuVariant: 'preferences.menuVariant.help',
};

/**
 * The person's own choices (ADR-044, *Configuration → General*): dashboard style, theme, density and
 * menu variant. Each has *Use the station default*; the station default is set by an administrator in
 * *Configuration → Interface*. The choices follow the person to every device after sign-in.
 */
export function InterfacePreferencesPicker() {
  const service = useOptionalPreferencesService();
  if (service === null) return null;
  return <Picker />;
}

/**
 * One choice with *Use the station default* and the values it may take. The dashboard header uses it too, so the choice is the
 * same control in both places; `help` is the explanation under it.
 */
export function ChoiceField({ choiceKey, help = true }: { readonly choiceKey: ChoiceKey; readonly help?: boolean }) {
  const { t } = useI18n();
  const { state, update } = useUiPreferences();
  const id = useId();
  const station = state.defaults;
  const own = state.document?.[choiceKey] ?? null;

  function nameOf(value: string): string {
    return t(`preferences.${choiceKey}.value.${value}` as TranslationKey);
  }
  /** The station default of a choice, as a name; the density default `style` is the density of the dashboard style. */
  const stationValue = station?.[choiceKey] ?? { dashboardStyle: 'widgets-story', theme: 'light', density: 'style', menuVariant: 'story' }[choiceKey];

  return (
    <div className="field">
      <label htmlFor={id}>{t(LABEL_KEY[choiceKey])}</label>
      <Select
        id={id}
        value={own ?? ''}
        onChange={(event) => {
          const value = event.target.value;
          update({ [choiceKey]: value === '' ? null : value });
        }}
      >
        <option value="">{t('preferences.useStation', { value: nameOf(stationValue) })}</option>
        {CHOICES[choiceKey].map((value) => (
          <option key={value} value={value} disabled={choiceKey === 'dashboardStyle' && !DRAWN_STYLES.has(value as DashboardStyle)}>
            {choiceKey === 'dashboardStyle' && !DRAWN_STYLES.has(value as DashboardStyle) ? t('preferences.comingSoon', { value: nameOf(value) }) : nameOf(value)}
          </option>
        ))}
      </Select>
      {help && <span className="field-help">{t(HELP_KEY[choiceKey])}</span>}
    </div>
  );
}

function Picker() {
  const { t } = useI18n();
  const { state, resolveConflict } = useUiPreferences();

  return (
    <div className="interface-preferences">
      <p className="layout-style-title">{t('preferences.title')}</p>
      <p className="field-help">{t('preferences.help')}</p>
      {state.conflict !== null && (
        <Alert tone="attention" title={t('preferences.conflict.title')}>
          <p>{t('preferences.conflict.text')}</p>
          <div className="form-actions">
            <Button
              variant="secondary"
              onClick={() => {
                void resolveConflict('mine');
              }}
            >
              {t('preferences.conflict.keepMine')}
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                void resolveConflict('theirs');
              }}
            >
              {t('preferences.conflict.useOther')}
            </Button>
          </div>
        </Alert>
      )}
      <div className="interface-preferences-grid">
        {(Object.keys(CHOICES) as ChoiceKey[]).map((key) => (
          <ChoiceField key={key} choiceKey={key} />
        ))}
      </div>
      <p className="field-help" aria-live="polite">
        {t(STATUS_KEY[state.status])}
      </p>
    </div>
  );
}
