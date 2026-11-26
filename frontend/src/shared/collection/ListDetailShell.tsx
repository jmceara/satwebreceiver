// SPDX-License-Identifier: GPL-3.0-or-later

import { useState, type ReactNode } from 'react';

import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Input } from '../../components/Input';
import { TabPanel } from '../../components/TabPanel';
import { Tabs } from '../../components/Tabs';
import { useI18n } from '../../i18n/useI18n';
import { DetailBody } from './DetailBody';
import { ItemAlert } from './ItemAlert';
import { StateMark } from './StateMark';
import type { CollectionItem, ItemSection, ScreenDescription } from './types';
import { collectionIdPrefix } from './route';

export interface ShellProps {
  readonly description: ScreenDescription;
  /** The chosen item; `null` when the route names an item that does not exist. */
  readonly item: CollectionItem | null;
  /** The chosen section; `null` when the route names a section the item does not have. */
  readonly section: ItemSection | null;
  /** The route names an item (*levels* shows the list when it does not). */
  readonly itemNamed: boolean;
  /** The route names a section (*levels* shows the item itself when it does not). */
  readonly sectionNamed: boolean;
  /** Drawn in place of the detail when the item or the section does not exist. */
  readonly notFound: ReactNode;
  readonly onOpenItem: (id: string) => void;
  readonly onOpenSection: (id: string) => void;
  /** Goes back to the list (the address of the screen with no item); *table-panel* closes its panel with it. */
  readonly onCloseItem: () => void;
  readonly onDirtyChange: (dirty: boolean) => void;
}

/** The name and description a filter matches, ignoring case. */
export function matches(item: CollectionItem, filter: string): boolean {
  const text = filter.trim().toLocaleLowerCase();
  return text === '' || item.name.toLocaleLowerCase().includes(text) || item.description.toLocaleLowerCase().includes(text);
}

/** The header of an item: name, state, tag, description, actions, and its alert. */
export function ItemHeader({ item }: { readonly item: CollectionItem }) {
  return (
    <div className="collection-item-header">
      <div className="collection-item-title">
        <h2>{item.name}</h2>
        <StateMark state={item.state} word />
        {item.tag !== undefined && <Badge dot={false}>{item.tag}</Badge>}
      </div>
      <p className="collection-item-description">{item.description}</p>
      {item.actions !== undefined && item.actions.length > 0 && (
        <div className="collection-item-actions">
          {item.actions.map((action) => (
            <Button
              key={action.id}
              variant={action.primary === true ? 'primary' : action.danger === true ? 'danger' : 'secondary'}
              disabled={action.disabled}
              onClick={action.onAct}
            >
              {action.label}
            </Button>
          ))}
        </div>
      )}
      {item.alert !== undefined && <ItemAlert alert={item.alert} />}
    </div>
  );
}

/**
 * *List + detail* (ADR-038, docs/frontend/layout-styles.md#the-four-styles): one surface, the list on
 * the left (filter, one row per item, the count) and the chosen item on the right (header, alert,
 * section tabs, the section). Below 880 px the list stacks above the detail.
 */
export function ListDetailShell({ description, item, section, notFound, onOpenItem, onOpenSection, onDirtyChange }: ShellProps) {
  const { t } = useI18n();
  const [filter, setFilter] = useState('');
  const shown = description.items.filter((candidate) => matches(candidate, filter));
  const prefix = collectionIdPrefix(description.module);
  const count = description.items.length;

  return (
    <div className="collection-surface collection-list-detail" data-style="list-detail">
      <div className="collection-list-pane">
        <Input
          type="search"
          aria-label={t('collection.filter', { noun: description.noun.many })}
          placeholder={t('collection.filter', { noun: description.noun.many })}
          value={filter}
          onChange={(event) => {
            setFilter(event.currentTarget.value);
          }}
        />
        <ul className="collection-list" aria-label={description.title}>
          {shown.map((candidate) => (
            <li key={candidate.id}>
              <button
                type="button"
                className="collection-row"
                aria-current={candidate.id === item?.id ? 'true' : undefined}
                onClick={() => {
                  onOpenItem(candidate.id);
                }}
              >
                <StateMark state={candidate.state} />
                <span className="collection-row-text">
                  <span className="collection-row-name">{candidate.name}</span>
                  <span className="collection-row-description">{candidate.description}</span>
                  {candidate.state.reason !== undefined && candidate.state.reason !== '' && (
                    <span className="collection-row-reason">{candidate.state.reason}</span>
                  )}
                </span>
                <span className="collection-row-state">{candidate.state.name}</span>
              </button>
            </li>
          ))}
        </ul>
        {shown.length === 0 && <p className="detail-muted">{t('collection.noMatch')}</p>}
        <p className="collection-count">
          {t('collection.count', { count, noun: count === 1 ? description.noun.one : description.noun.many })}
        </p>
        {description.add !== undefined && (
          <Button variant="secondary" onClick={description.add.onAdd}>
            {description.add.label}
          </Button>
        )}
      </div>
      <div className="collection-detail-pane">
        {item === null || section === null ? (
          notFound
        ) : (
          <>
            <ItemHeader item={item} />
            {item.pending ?? (
              <>
                <Tabs
                  label={t('collection.sections', { name: item.name })}
                  idPrefix={prefix}
                  items={item.sections.map(({ id, label }) => ({ id, label }))}
                  selected={section.id}
                  onSelect={onOpenSection}
                />
                <TabPanel idPrefix={prefix} id={section.id} selected>
                  <DetailBody key={`${item.id}/${section.id}`} section={section} onDirtyChange={onDirtyChange} />
                </TabPanel>
              </>
            )}
          </>
        )}
      </div>
    </div>
  );
}
