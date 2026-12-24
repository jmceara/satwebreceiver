// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useMemo, useState } from 'react';

import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Input } from '../../components/Input';
import { Modal } from '../../components/Modal';
import { panelId, Tabs, type TabItem } from '../../components/Tabs';
import { StateBadge } from '../../components/StateBadge';
import { useI18n } from '../../i18n/useI18n';
import { DASHBOARD_PRESETS, type DashboardPreset } from '../preferences';
import { visibilityOf, type Environment, type WidgetRegistry } from './registry';
import { WIDGET_CATEGORIES, type DashboardStyleDefinition, type WidgetDefinition, type WidgetInstance } from './types';

/** An instance of the page that has no place on this device class. */
export interface HiddenInstance {
  readonly instance: WidgetInstance;
  readonly definition: WidgetDefinition<never> | undefined;
}

interface PickerProps {
  readonly style: DashboardStyleDefinition;
  readonly registry: WidgetRegistry;
  readonly environment: Environment;
  /** Types already on the page. */
  readonly present: ReadonlySet<string>;
  readonly hidden: readonly HiddenInstance[];
  /** Number of widgets of this page that only the Advanced mode shows. */
  readonly advancedCount: number;
  readonly onAdd: (type: string) => void;
  readonly onShow: (id: string) => void;
  readonly onRemove: (id: string) => void;
  readonly onPreset: (preset: DashboardPreset) => void;
  readonly onClose: () => void;
}

/** The picker of edit mode: hidden widgets first, the presets, and the catalogue by category with a search. */
export function Picker({ style, registry, environment, present, hidden, advancedCount, onAdd, onShow, onRemove, onPreset, onClose }: PickerProps) {
  const { t } = useI18n();
  const prefix = useId();
  const [tab, setTab] = useState(hidden.length > 0 ? 'hidden' : 'all');
  const [query, setQuery] = useState('');

  const tabs: TabItem[] = [
    { id: 'hidden', label: `${t('widgets.picker.tabHidden')} (${String(hidden.length)})` },
    { id: 'presets', label: t('widgets.picker.tabPresets') },
    { id: 'all', label: t('widgets.picker.tabAll') },
    ...WIDGET_CATEGORIES.map((category) => ({ id: category, label: t(`widgets.category.${category}`) })),
  ];

  const needle = query.trim().toLowerCase();
  const matches = (definition: WidgetDefinition<never>): boolean =>
    needle === '' || `${t(definition.titleKey)} ${t(definition.descriptionKey)}`.toLowerCase().includes(needle);

  const offered = useMemo(
    () => registry.definitions.filter((definition) => style.offers === undefined || style.offers.includes(definition.type)),
    [registry, style],
  );
  const catalogue = offered.filter((definition) => (tab === 'all' || definition.category === tab) && matches(definition));
  const showsCatalogue = tab !== 'hidden' && tab !== 'presets';
  const shownHidden = hidden.filter(({ definition }) => definition === undefined || matches(definition));

  return (
    <Modal open title={t('widgets.picker.title')} closeLabel={t('widgets.picker.close')} onClose={onClose} size="large">
      <div className="widget-picker">
        <Input
          type="search"
          aria-label={t('widgets.picker.search')}
          placeholder={t('widgets.picker.search')}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
          }}
        />
        <Tabs label={t('widgets.picker.tabs')} idPrefix={prefix} items={tabs} selected={tab} onSelect={setTab} />
        <div role="tabpanel" id={panelId(prefix, tab)} aria-labelledby={`${prefix}-tab-${tab}`} className="widget-picker-panel">
          {tab === 'presets' && (
            <ul className="widget-picker-list">
              {DASHBOARD_PRESETS.map((preset) => (
                <li key={preset} className="widget-picker-item">
                  <div>
                    <strong>{t(`widgets.presets.${preset}`)}</strong>
                    <p>{t(`widgets.presets.${preset}Text`)}</p>
                  </div>
                  <Button
                    size="small"
                    onClick={() => {
                      onPreset(preset);
                    }}
                  >
                    {t('widgets.presets.apply')}
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {tab === 'hidden' && (
            <>
              {shownHidden.length === 0 && <p className="widget-picker-empty">{t('widgets.picker.noHidden')}</p>}
              <ul className="widget-picker-list">
                {shownHidden.map(({ instance, definition }) => (
                  <li key={instance.id} className="widget-picker-item">
                    {definition === undefined ? (
                      <>
                        <div>
                          <strong>{instance.type}</strong>
                          <p>{t('widgets.picker.unknownText')}</p>
                          <Badge tone="attention">{t('widgets.picker.unknownTitle')}</Badge>
                        </div>
                        <Button
                          size="small"
                          variant="danger"
                          onClick={() => {
                            onRemove(instance.id);
                          }}
                        >
                          {t('common.delete')}
                        </Button>
                      </>
                    ) : (
                      <>
                        <div>
                          <strong>{t(definition.titleKey)}</strong>
                          <p>{t(definition.descriptionKey)}</p>
                        </div>
                        <Button
                          size="small"
                          onClick={() => {
                            onShow(instance.id);
                          }}
                        >
                          {t('widgets.picker.show')}
                        </Button>
                      </>
                    )}
                  </li>
                ))}
              </ul>
            </>
          )}
          {showsCatalogue && (
            <>
              {catalogue.length === 0 && <p className="widget-picker-empty">{t('widgets.picker.noMatch')}</p>}
              <ul className="widget-picker-list">
                {catalogue.map((definition) => {
                  const visibility = visibilityOf(definition, environment, style.offers);
                  const onPage = !definition.multiple && present.has(definition.type);
                  const addable = visibility === 'ok' && !onPage;
                  return (
                    <li key={definition.type} className="widget-picker-item">
                      <div>
                        <strong>{t(definition.titleKey)}</strong>
                        <p>{t(definition.descriptionKey)}</p>
                        {visibility === 'notImplemented' && <StateBadge state="Not Implemented" />}
                        {visibility === 'unsupported' && <StateBadge state="Unsupported" />}
                        {onPage && visibility === 'ok' && <Badge dot={false}>{t('widgets.picker.onPage')}</Badge>}
                        {(visibility === 'forbidden' || visibility === 'advanced' || visibility === 'unknown') && (
                          <Badge dot={false}>{t('widgets.picker.notOffered')}</Badge>
                        )}
                      </div>
                      <Button
                        size="small"
                        variant="primary"
                        disabled={!addable}
                        onClick={() => {
                          onAdd(definition.type);
                        }}
                      >
                        {t('widgets.picker.add')}
                      </Button>
                    </li>
                  );
                })}
              </ul>
              <p className="field-help">{t('widgets.picker.addedToBottom')}</p>
            </>
          )}
          {advancedCount > 0 && <p className="field-help">{t('widgets.edit.advancedHidden', { count: advancedCount })}</p>}
        </div>
      </div>
    </Modal>
  );
}
