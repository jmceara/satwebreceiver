// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight, Plus } from 'lucide-react';
import { useEffect, useRef, type RefObject } from 'react';
import { Link } from 'react-router';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { TabPanel } from '../../components/TabPanel';
import { Tabs } from '../../components/Tabs';
import { useI18n } from '../../i18n/useI18n';
import { DetailBody } from './DetailBody';
import { focusHeading } from './LevelsShell';
import { ItemHeader, type ShellProps } from './ListDetailShell';
import { collectionIdPrefix, collectionPath } from './route';
import { StateMark } from './StateMark';
import type { CollectionItem, ScreenDescription } from './types';

/** The summary columns of an item in one line (*L-band · Airspy · Meteor-M2 3*); empty values are left out. */
function summaryLine(description: ScreenDescription, item: CollectionItem): string {
  return (description.summaryColumns ?? [])
    .map((column) => item.summary?.[column.id] ?? '')
    .filter((value) => value !== '')
    .join(' · ');
}

/** The plain list: state mark, name and description, the summary in one line, the state, a chevron. */
function ItemList({
  description,
  settled,
  lastOpened,
  onOpenItem,
}: {
  readonly description: ScreenDescription;
  readonly settled: RefObject<boolean>;
  readonly lastOpened: RefObject<string | null>;
  readonly onOpenItem: (id: string) => void;
}) {
  const { t } = useI18n();
  const root = useRef<HTMLDivElement>(null);
  const count = description.items.length;

  useEffect(() => {
    // Back from an item: the row it was opened from takes the focus.
    if (!settled.current || lastOpened.current === null) return;
    root.current?.querySelector<HTMLElement>(`[data-item="${CSS.escape(lastOpened.current)}"]`)?.focus();
  }, [settled, lastOpened]);

  return (
    <div className="page-list-view" ref={root}>
      <ul className="page-list" aria-label={description.title}>
        {description.items.map((candidate) => {
          const summary = summaryLine(description, candidate);
          const reason = candidate.state.reason;
          return (
            <li key={candidate.id}>
              <button
                type="button"
                className="page-row"
                data-item={candidate.id}
                onClick={() => {
                  lastOpened.current = candidate.id;
                  onOpenItem(candidate.id);
                }}
              >
                <StateMark state={candidate.state} />
                <span className="page-row-text">
                  <span className="page-row-name">{candidate.name}</span>
                  <span className="page-row-description">{candidate.description}</span>
                  {summary !== '' && <span className="page-row-summary">{summary}</span>}
                  {reason !== undefined && reason !== '' && <span className="page-row-description">{reason}</span>}
                </span>
                <span className="page-row-state">{candidate.state.name}</span>
                <Icon icon={ChevronRight} />
              </button>
            </li>
          );
        })}
      </ul>
      <p className="collection-count">
        {t('collection.count', { count, noun: count === 1 ? description.noun.one : description.noun.many })}
      </p>
      {description.add !== undefined && (
        <Button variant="secondary" onClick={description.add.onAdd}>
          <Icon icon={Plus} />
          {description.add.label}
        </Button>
      )}
    </div>
  );
}

/**
 * *A page per item* (ADR-038, docs/frontend/layout-styles.md#the-four-styles): with no item in the address, a plain
 * list; with one, the page of the item on one surface: back link, the large name with state and tag, the actions,
 * the alert, the section tabs and the section. A Settings section shows its groups as a list beside one group.
 */
export function ItemPageShell({ description, item, section, itemNamed, notFound, onOpenItem, onOpenSection, onDirtyChange }: ShellProps) {
  const { t } = useI18n();
  const settled = useRef(false);
  const lastOpened = useRef<string | null>(null);
  const page = useRef<HTMLDivElement>(null);
  const prefix = collectionIdPrefix(description.module);
  const itemId = item?.id ?? null;

  // Opening an item moves the focus to its name, as a screen reader needs; the first draw is left alone
  // (this effect runs before the one that marks the shell as drawn).
  useEffect(() => {
    if (itemId !== null && settled.current) focusHeading(page.current);
  }, [itemId]);
  useEffect(() => {
    settled.current = true;
  }, []);

  if (!itemNamed) {
    return (
      <div className="collection-surface collection-item-page" data-style="item-page" data-view="list" data-manages-focus>
        <ItemList description={description} settled={settled} lastOpened={lastOpened} onOpenItem={onOpenItem} />
      </div>
    );
  }

  return (
    <div className="collection-surface collection-item-page" data-style="item-page" data-view="page" data-manages-focus ref={page}>
      <Link className="levels-back" to={collectionPath(description.module)} aria-label={t('collection.backTo', { name: description.title })}>
        <Icon icon={ChevronLeft} />
        {description.title}
      </Link>
      {item === null ? (
        notFound
      ) : (
        <>
          <ItemHeader item={item} />
          {section === null ? (
            notFound
          ) : (
            (item.pending ?? (
              <>
                <Tabs
                  label={t('collection.sections', { name: item.name })}
                  idPrefix={prefix}
                  items={item.sections.map(({ id, label }) => ({ id, label }))}
                  selected={section.id}
                  onSelect={onOpenSection}
                />
                <TabPanel idPrefix={prefix} id={section.id} selected>
                  <DetailBody key={`${item.id}/${section.id}`} section={section} navigation={{ type: 'list' }} onDirtyChange={onDirtyChange} />
                </TabPanel>
              </>
            ))
          )}
        </>
      )}
    </div>
  );
}
