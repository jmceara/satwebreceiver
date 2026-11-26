// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronRight, Plus } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';

import { Button } from '../../components/Button';
import { cx } from '../../components/cx';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { TabPanel } from '../../components/TabPanel';
import { Tabs } from '../../components/Tabs';
import { useI18n } from '../../i18n/useI18n';
import { DetailBody } from './DetailBody';
import { ItemHeader, matches, type ShellProps } from './ListDetailShell';
import { SidePanel } from './SidePanel';
import { StateMark } from './StateMark';
import type { CollectionItem, ItemAction } from './types';
import { collectionIdPrefix } from './route';

/** An item that asks for a look: a warning or an error, or an alert that is not just information. */
export function needsAttention(item: CollectionItem): boolean {
  return (
    item.state.name === 'Warning' ||
    item.state.name === 'Error' ||
    item.alert?.tone === 'attention' ||
    item.alert?.tone === 'error'
  );
}

/** The action drawn on the row of the table: the first one the description marks as quick. */
export function quickAction(item: CollectionItem): ItemAction | undefined {
  return item.actions?.find((action) => action.quick === true);
}

type View = 'all' | 'attention';

/**
 * *Table + side panel* (ADR-038, docs/frontend/layout-styles.md#the-four-styles): search, the *All / Needs
 * attention* filter and the add action above a table (state, name, the summary columns, a quick action, an open
 * button). The item the route names opens in a side panel over it: header, actions, alert, the sections as a
 * segmented control, the section and the save bar. The panel closes by the address, so the unsaved-changes prompt
 * of the host runs first; the focus returns to the row.
 */
export function TablePanelShell({ description, item, section, itemNamed, notFound, onOpenItem, onOpenSection, onCloseItem, onDirtyChange }: ShellProps) {
  const { t } = useI18n();
  const [filter, setFilter] = useState('');
  const [view, setView] = useState<View>('all');
  const root = useRef<HTMLDivElement>(null);
  const lastOpened = useRef<string | null>(null);
  const wasOpen = useRef(false);
  const columns = description.summaryColumns ?? [];
  const attention = description.items.filter(needsAttention);
  const shown = (view === 'attention' ? attention : description.items).filter((candidate) => matches(candidate, filter));
  const hasQuick = description.items.some((candidate) => quickAction(candidate) !== undefined);
  const open = itemNamed && item !== null;
  const openId = open ? item.id : null;
  const prefix = collectionIdPrefix(description.module);
  const count = description.items.length;

  useEffect(() => {
    if (openId !== null) lastOpened.current = openId;
    if (wasOpen.current && openId === null && lastOpened.current !== null) {
      root.current?.querySelector<HTMLElement>(`[data-item="${CSS.escape(lastOpened.current)}"]`)?.focus();
    }
    wasOpen.current = openId !== null;
  }, [openId]);

  const openItem = (id: string) => {
    lastOpened.current = id;
    onOpenItem(id);
  };

  if (itemNamed && item === null) {
    return (
      <div className="collection-surface collection-table-panel" data-style="table-panel">
        <div className="collection-table-empty">{notFound}</div>
      </div>
    );
  }

  const filterButton = (id: View, label: string, total: number) => (
    <button
      type="button"
      className="collection-segment"
      aria-pressed={view === id}
      onClick={() => {
        setView(id);
      }}
    >
      {label}
      <span className="collection-segment-count">{total}</span>
    </button>
  );

  return (
    <div className="collection-surface collection-table-panel" data-style="table-panel" data-manages-focus ref={root}>
      <div className="collection-table-toolbar">
        <Input
          type="search"
          aria-label={t('collection.filter', { noun: description.noun.many })}
          placeholder={t('collection.filter', { noun: description.noun.many })}
          value={filter}
          onChange={(event) => {
            setFilter(event.currentTarget.value);
          }}
        />
        <div className="collection-segments" role="group" aria-label={t('collection.show')}>
          {filterButton('all', t('collection.viewAll'), count)}
          {filterButton('attention', t('collection.viewAttention'), attention.length)}
        </div>
        {description.add !== undefined && (
          <Button variant="secondary" onClick={description.add.onAdd}>
            <Icon icon={Plus} />
            {description.add.label}
          </Button>
        )}
      </div>
      <div className="collection-table-scroll">
        <table className="collection-table" aria-label={description.title}>
          <thead>
            <tr>
              <th scope="col" className="collection-table-state">
                {t('collection.state')}
              </th>
              <th scope="col">{t('collection.name')}</th>
              {columns.map((column) => (
                <th key={column.id} scope="col" className="collection-table-extra">
                  {column.label}
                </th>
              ))}
              {hasQuick && (
                <th scope="col" className="collection-table-extra">
                  <span className="visually-hidden">{t('collection.quick')}</span>
                </th>
              )}
              <th scope="col" className="collection-table-open">
                <span className="visually-hidden">{t('collection.open')}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {shown.map((candidate) => {
              const quick = quickAction(candidate);
              return (
                <tr key={candidate.id} data-open={candidate.id === openId ? 'true' : undefined}>
                  <td className="collection-table-state">
                    <StateMark state={candidate.state} word />
                  </td>
                  <td>
                    <button
                      type="button"
                      className="collection-table-name"
                      data-item={candidate.id}
                      onClick={() => {
                        openItem(candidate.id);
                      }}
                    >
                      {candidate.name}
                    </button>
                    <span className="collection-row-description">{candidate.description}</span>
                  </td>
                  {columns.map((column) => (
                    <td key={column.id} className="collection-table-extra">
                      {candidate.summary?.[column.id] ?? '—'}
                    </td>
                  ))}
                  {hasQuick && (
                    <td className="collection-table-extra">
                      {quick !== undefined && (
                        <Button
                          variant={quick.danger === true ? 'danger' : 'secondary'}
                          disabled={quick.disabled}
                          aria-label={t('collection.quickFor', { action: quick.label, name: candidate.name })}
                          onClick={quick.onAct}
                        >
                          {quick.label}
                        </Button>
                      )}
                    </td>
                  )}
                  <td className="collection-table-open">
                    <button
                      type="button"
                      className="collection-table-chevron"
                      aria-label={t('collection.openItem', { name: candidate.name })}
                      onClick={() => {
                        openItem(candidate.id);
                      }}
                    >
                      <Icon icon={ChevronRight} />
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {shown.length === 0 && <p className={cx('detail-muted', 'collection-table-empty')}>{t('collection.noMatch')}</p>}
      <p className="collection-count collection-table-count">
        {t('collection.count', { count, noun: count === 1 ? description.noun.one : description.noun.many })}
      </p>
      {open && (
        <SidePanel label={item.name} closeLabel={t('common.close')} onClose={onCloseItem}>
          <ItemHeader item={item} />
          {section === null ? (
            notFound
          ) : (
            (item.pending ?? (
              <>
                <div className="collection-segmented">
                  <Tabs
                    label={t('collection.sections', { name: item.name })}
                    idPrefix={prefix}
                    items={item.sections.map(({ id, label }) => ({ id, label }))}
                    selected={section.id}
                    onSelect={onOpenSection}
                  />
                </div>
                <TabPanel idPrefix={prefix} id={section.id} selected>
                  <DetailBody key={`${item.id}/${section.id}`} section={section} onDirtyChange={onDirtyChange} />
                </TabPanel>
              </>
            ))
          )}
        </SidePanel>
      )}
    </div>
  );
}
