// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight, Plus } from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { Link } from 'react-router';

import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import type { Translator } from '../../i18n/translate';
import { useI18n } from '../../i18n/useI18n';
import { useInterfaceMode, type InterfaceMode } from '../interfaceMode';
import { DetailBody } from './DetailBody';
import { ItemHeader, matches, type ShellProps } from './ListDetailShell';
import { collectionPath } from './route';
import { visibleGroups } from './SettingsBody';
import { StateMark } from './StateMark';
import type { CollectionItem, ItemSection, ScreenDescription, SectionBlock, SettingsBlock } from './types';

type TranslateFn = Translator['t'];

/** Moves focus to the heading of the level just opened, as a screen reader needs; the first draw is left alone. */
export function focusHeading(root: HTMLElement | null): void {
  const heading = root?.querySelector<HTMLElement>('h2');
  if (heading === null || heading === undefined) return;
  heading.tabIndex = -1;
  heading.focus();
}

/** What a block of a section holds, in a few words (*4 settings · 26 in Advanced*, *14 stages*, *3 events*). */
function blockSummary(block: SectionBlock, mode: InterfaceMode, t: TranslateFn): string {
  switch (block.kind) {
    case 'settings': {
      const { groups, hidden } = visibleGroups(block.groups, mode);
      const shown = groups.reduce((total, group) => total + group.fields.length, 0);
      const count = t('collection.settingsCount', { count: shown });
      return hidden > 0 ? `${count} · ${t('collection.inAdvanced', { count: hidden })}` : count;
    }
    case 'stages':
      return t('collection.stagesCount', { count: block.stages.length });
    case 'events':
      return t('collection.eventsCount', { count: block.events.length });
    case 'facts':
      return t('collection.factsCount', { count: block.rows.length });
    case 'chips':
      return block.groups.map((group) => group.label).join(', ');
    case 'text':
      return '';
    case 'live':
      return block.summary ?? '';
  }
}

/** The summary line of a section row at level 1; empty when the section has nothing to count. */
export function sectionSummary(section: ItemSection, mode: InterfaceMode, t: TranslateFn): string {
  return section.blocks
    .map((block) => blockSummary(block, mode, t))
    .filter((part) => part !== '')
    .join(' · ');
}

function BackLink({ to, name, onClick }: { readonly to?: string; readonly name: string; readonly onClick?: () => void }) {
  const { t } = useI18n();
  const content = (
    <>
      <Icon icon={ChevronLeft} />
      {name}
    </>
  );
  return to === undefined ? (
    <button type="button" className="levels-back" aria-label={t('collection.backTo', { name })} onClick={onClick}>
      {content}
    </button>
  ) : (
    <Link className="levels-back" to={to} aria-label={t('collection.backTo', { name })}>
      {content}
    </Link>
  );
}

interface LevelProps {
  readonly description: ScreenDescription;
  /** `true` once the shell has been drawn: a level opened after that takes the focus. */
  readonly settled: RefObject<boolean>;
}

/** Level 0: the search, the items and the add action as the last row. */
function ListLevel({
  description,
  settled,
  lastOpened,
  onOpenItem,
}: LevelProps & { readonly lastOpened: RefObject<string | null>; readonly onOpenItem: (id: string) => void }) {
  const { t } = useI18n();
  const [filter, setFilter] = useState('');
  const root = useRef<HTMLDivElement>(null);
  const shown = description.items.filter((candidate) => matches(candidate, filter));

  useEffect(() => {
    // Back from an item: the row it was opened from takes the focus.
    if (!settled.current || lastOpened.current === null) return;
    root.current?.querySelector<HTMLElement>(`[data-item="${CSS.escape(lastOpened.current)}"]`)?.focus();
  }, [settled, lastOpened]);

  return (
    <div className="levels-level" data-level="0" ref={root}>
      <Input
        type="search"
        aria-label={t('collection.filter', { noun: description.noun.many })}
        placeholder={t('collection.filter', { noun: description.noun.many })}
        value={filter}
        onChange={(event) => {
          setFilter(event.currentTarget.value);
        }}
      />
      <ul className="levels-list" aria-label={description.title}>
        {shown.map((candidate) => (
          <li key={candidate.id}>
            <button
              type="button"
              className="levels-row"
              data-item={candidate.id}
              onClick={() => {
                lastOpened.current = candidate.id;
                onOpenItem(candidate.id);
              }}
            >
              <StateMark state={candidate.state} />
              <span className="levels-row-text">
                <span className="levels-row-name">{candidate.name}</span>
                <span className="levels-row-summary">{candidate.description}</span>
                {candidate.state.reason !== undefined && candidate.state.reason !== '' && (
                  <span className="levels-row-summary">{candidate.state.reason}</span>
                )}
              </span>
              <span className="levels-row-state">{candidate.state.name}</span>
              <Icon icon={ChevronRight} />
            </button>
          </li>
        ))}
        {shown.length > 0 && description.add !== undefined && (
          <li>
            <button type="button" className="levels-row levels-add" onClick={description.add.onAdd}>
              <Icon icon={Plus} />
              <span className="levels-row-name">{description.add.label}</span>
            </button>
          </li>
        )}
      </ul>
      {shown.length === 0 && <p className="detail-muted">{t('collection.noMatch')}</p>}
      {shown.length === 0 && description.add !== undefined && (
        <button type="button" className="levels-row levels-add" onClick={description.add.onAdd}>
          <Icon icon={Plus} />
          <span className="levels-row-name">{description.add.label}</span>
        </button>
      )}
      <p className="collection-count">
        {t('collection.count', {
          count: description.items.length,
          noun: description.items.length === 1 ? description.noun.one : description.noun.many,
        })}
      </p>
    </div>
  );
}

/** Level 1: the item (header, alert, actions), *Information* and *More*, one row per other section. */
function ItemLevel({
  description,
  item,
  settled,
  onOpenSection,
}: LevelProps & { readonly item: CollectionItem; readonly onOpenSection: (id: string) => void }) {
  const { t } = useI18n();
  const { mode } = useInterfaceMode();
  const root = useRef<HTMLDivElement>(null);
  const [overview, ...others] = item.sections;

  useEffect(() => {
    if (settled.current) focusHeading(root.current);
  }, [settled]);

  return (
    <div className="levels-level" data-level="1" ref={root}>
      <BackLink to={collectionPath(description.module)} name={description.title} />
      <ItemHeader item={item} />
      {item.pending ?? (
        <>
          {overview !== undefined && (
            <section className="levels-group" aria-labelledby="levels-information">
              <h3 className="levels-group-title" id="levels-information">
                {t('collection.information')}
              </h3>
              <DetailBody key={overview.id} section={overview} />
            </section>
          )}
          {others.length > 0 && (
            <section className="levels-group" aria-labelledby="levels-more">
              <h3 className="levels-group-title" id="levels-more">
                {t('collection.more')}
              </h3>
              <ul className="levels-list">
                {others.map((other) => {
                  const summary = sectionSummary(other, mode, t);
                  return (
                    <li key={other.id}>
                      <button
                        type="button"
                        className="levels-row"
                        onClick={() => {
                          onOpenSection(other.id);
                        }}
                      >
                        <span className="levels-row-text">
                          <span className="levels-row-name">{other.label}</span>
                          {summary !== '' && <span className="levels-row-summary">{summary}</span>}
                        </span>
                        <Icon icon={ChevronRight} />
                      </button>
                    </li>
                  );
                })}
              </ul>
            </section>
          )}
        </>
      )}
    </div>
  );
}

/**
 * Level 2: one section. A Settings section lists its groups; one group is level 3 with the save bar.
 * The group is component state, so the edits of the groups already visited are kept while the user
 * moves between the group list and a group; the address stays that of the section.
 */
function SectionLevel({
  description,
  item,
  section,
  settled,
  onDirtyChange,
}: LevelProps & {
  readonly item: CollectionItem;
  readonly section: ItemSection;
  readonly onDirtyChange: (dirty: boolean) => void;
}) {
  const { mode } = useInterfaceMode();
  const [group, setGroup] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const settings = section.blocks.find((block): block is SettingsBlock => block.kind === 'settings');
  // A group the mode no longer shows (Advanced switched off while it was open) falls back to the list.
  const open =
    settings !== undefined && group !== null && visibleGroups(settings.groups, mode).groups.some((candidate) => candidate.id === group)
      ? group
      : null;

  useEffect(() => {
    if (settled.current) focusHeading(root.current);
  }, [settled, open]);

  let heading: ReactNode;
  if (open === null) {
    heading = (
      <>
        <BackLink to={collectionPath(description.module, item.id)} name={item.name} />
        <h2 className="levels-title">{section.label}</h2>
      </>
    );
  } else {
    heading = (
      <BackLink
        name={section.label}
        onClick={() => {
          setGroup(null);
        }}
      />
    );
  }

  return (
    <div className="levels-level" data-level={open === null ? '2' : '3'} ref={root}>
      {heading}
      <DetailBody
        section={section}
        navigation={open === null ? { type: 'rows', onOpen: setGroup } : { type: 'single', group: open, headingLevel: 2 }}
        only={open === null ? undefined : 'settings'}
        onDirtyChange={onDirtyChange}
      />
    </div>
  );
}

/**
 * *Levels* (ADR-038, docs/frontend/layout-styles.md#the-four-styles): one centred column of grouped
 * lists, one subject per screen, the default on a phone. The route gives the level: no item is the
 * list (0), an item or its first section the item (1), another section its content (2); a group of
 * a Settings section (3) is component state. Back links go one level up, like the browser's back.
 */
export function LevelsShell({ description, item, section, itemNamed, sectionNamed, notFound, onOpenItem, onOpenSection, onDirtyChange }: ShellProps) {
  const settled = useRef(false);
  const lastOpened = useRef<string | null>(null);
  useEffect(() => {
    settled.current = true;
  }, []);

  let level: ReactNode;
  if (!itemNamed) {
    level = <ListLevel description={description} settled={settled} lastOpened={lastOpened} onOpenItem={onOpenItem} />;
  } else if (item === null || (section === null && sectionNamed)) {
    level = (
      <div className="levels-level" data-level="1">
        {notFound}
      </div>
    );
  } else if (section === null || section === item.sections[0]) {
    level = <ItemLevel description={description} item={item} settled={settled} onOpenSection={onOpenSection} />;
  } else {
    level = (
      <SectionLevel
        key={`${item.id}/${section.id}`}
        description={description}
        item={item}
        section={section}
        settled={settled}
        onDirtyChange={onDirtyChange}
      />
    );
  }

  return (
    <div className="collection-surface collection-levels" data-style="levels" data-manages-focus>
      {level}
    </div>
  );
}
