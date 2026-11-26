// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowRight } from 'lucide-react';
import { Fragment } from 'react';

import { cx } from '../../components/cx';
import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { SettingsBody } from './SettingsBody';
import { StateMark } from './StateMark';
import type { BlockKind, ChipsBlock, EventsBlock, FactsBlock, GroupNavigation, ItemSection, SectionBlock, StagesBlock } from './types';

function Heading({ text }: { readonly text: string | undefined }) {
  return text === undefined ? null : <h3 className="detail-heading">{text}</h3>;
}

function Facts({ block }: { readonly block: FactsBlock }) {
  const { t } = useI18n();
  return (
    <div className="detail-block">
      <Heading text={block.heading} />
      {block.flow !== undefined && block.flow.length > 0 && (
        <ol className="detail-flow" aria-label={t('collection.flow')}>
          {block.flow.map((step, index) => (
            <li key={step}>
              {index > 0 && <Icon icon={ArrowRight} />}
              <span className="detail-flow-step">{step}</span>
            </li>
          ))}
        </ol>
      )}
      <dl className="detail-facts">
        {block.rows.map((row) => (
          <div key={row.id} className="detail-fact">
            <dt>{row.label}</dt>
            <dd>
              <span className={cx('detail-fact-value', row.mono === true && 'mono')}>
                {row.value}
                {row.unit !== undefined && <span className="detail-fact-unit"> {row.unit}</span>}
              </span>
              {row.note !== undefined && <span className="detail-fact-note">{row.note}</span>}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

function Stages({ block }: { readonly block: StagesBlock }) {
  return (
    <div className="detail-block">
      <Heading text={block.heading} />
      {block.stages.length === 0 && block.empty !== undefined ? (
        <p className="detail-muted">{block.empty}</p>
      ) : (
        <ol className="detail-stages">
          {block.stages.map((stage, index) => (
            <li key={stage.id} className="detail-stage">
              <span className="detail-stage-number mono" aria-hidden="true">
                {index + 1}
              </span>
              <span className="detail-stage-name">{stage.name}</span>
              <span className="detail-stage-kind">{stage.kind}</span>
              {stage.state !== undefined ? (
                <StateMark state={stage.state} word />
              ) : (
                stage.types !== undefined && <span className="detail-stage-types mono">{stage.types}</span>
              )}
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}

function Chips({ block }: { readonly block: ChipsBlock }) {
  const { t } = useI18n();
  return (
    <div className="detail-block">
      <Heading text={block.heading} />
      {block.groups.map((group) => (
        <div key={group.id} className="detail-chip-group">
          <span className="detail-chip-label" id={`detail-chips-${group.id}`}>
            {group.label}
          </span>
          {group.chips.length === 0 ? (
            <span className="detail-muted">{group.empty ?? '—'}</span>
          ) : (
            <ul className="detail-chips" aria-labelledby={`detail-chips-${group.id}`}>
              {group.chips.map((chip) => (
                <li key={chip.label} className={cx('detail-chip', chip.unsupported === true && 'unsupported')}>
                  {chip.label}
                  {chip.unsupported === true && <span className="visually-hidden"> ({t('collection.unsupported')})</span>}
                </li>
              ))}
            </ul>
          )}
        </div>
      ))}
    </div>
  );
}

function Events({ block }: { readonly block: EventsBlock }) {
  const { formatDateTime } = useI18n();
  const events = [...block.events].sort((a, b) => Date.parse(b.time) - Date.parse(a.time));
  return (
    <div className="detail-block">
      <Heading text={block.heading} />
      {events.length === 0 && block.empty !== undefined ? (
        <p className="detail-muted">{block.empty}</p>
      ) : (
        <ol className="detail-events">
          {events.map((event) => {
            const date = new Date(event.time);
            return (
              <li key={event.id} className="detail-event">
                <time className="detail-event-time mono" dateTime={event.time}>
                  {Number.isNaN(date.getTime()) ? event.time : formatDateTime(date, 'utc')}
                </time>
                <StateMark state={event.state} />
                <span className="detail-event-text">{event.text}</span>
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}

function Block({
  block,
  navigation,
  onDirtyChange,
}: {
  readonly block: SectionBlock;
  readonly navigation: GroupNavigation;
  readonly onDirtyChange: ((dirty: boolean) => void) | undefined;
}) {
  switch (block.kind) {
    case 'text':
      return <p className="detail-text">{block.text}</p>;
    case 'facts':
      return <Facts block={block} />;
    case 'stages':
      return <Stages block={block} />;
    case 'chips':
      return <Chips block={block} />;
    case 'events':
      return <Events block={block} />;
    case 'settings':
      return <SettingsBody block={block} navigation={navigation} onDirtyChange={onDirtyChange} />;
    case 'live':
      return (
        <div className="detail-block detail-live">
          {block.heading !== undefined && <h3 className="detail-heading">{block.heading}</h3>}
          {block.content}
        </div>
      );
  }
}

interface DetailBodyProps {
  readonly section: ItemSection;
  /** How a Settings section is navigated in this style; groups that open and close by default. */
  readonly navigation?: GroupNavigation | undefined;
  /** Draws only the blocks of this kind (*levels* level 3 draws the Settings block alone); the others keep their place. */
  readonly only?: BlockKind | undefined;
  /** Unsaved edits of the Settings section; the shells ask before leaving with edits. */
  readonly onDirtyChange?: ((dirty: boolean) => void) | undefined;
}

/**
 * One section of an item, of any kind, in every style (ADR-038 decisions 5–7): blocks separated by
 * hairlines, never a card inside the body.
 */
export function DetailBody({ section, navigation = { type: 'disclosure' }, only, onDirtyChange }: DetailBodyProps) {
  // Keyed by kind and its count among the blocks of that kind, not by position: a block that comes or
  // goes above (a notice while something is read) must not remount the Settings block and drop its edits.
  const seen = new Map<string, number>();
  const keys = section.blocks.map((block) => {
    const count = seen.get(block.kind) ?? 0;
    seen.set(block.kind, count + 1);
    return `${block.kind}-${String(count)}`;
  });
  return (
    <div className="detail-body" data-section={section.id}>
      {section.blocks.map((block, index) =>
        only !== undefined && block.kind !== only ? null : (
          <Fragment key={keys[index]}>
            <Block block={block} navigation={navigation} onDirtyChange={onDirtyChange} />
          </Fragment>
        ),
      )}
    </div>
  );
}
