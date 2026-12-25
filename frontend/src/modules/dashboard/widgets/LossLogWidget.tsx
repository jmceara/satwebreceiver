// SPDX-License-Identifier: GPL-3.0-or-later

import { Waypoints } from 'lucide-react';
import { useState } from 'react';

import { EmptyState } from '../../../components/EmptyState';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { usePageActions } from '../../../shared/widgets/pageActions';
import type { WidgetProps } from '../../../shared/widgets/types';
import type { Leak } from '../data/chain';
import { usePageData } from '../data/PageData';
import { useChain } from '../data/useChain';

const FILTERS = ['all', 'lost', 'on-purpose'] as const;
type Filter = (typeof FILTERS)[number];
const FILTER_KEYS: Readonly<Record<Filter, TranslationKey>> = { all: 'chain.log.all', lost: 'chain.log.lost', 'on-purpose': 'chain.log.onPurpose' };

/** The bars end at this share: most losses are small, and beside a whole they would not be seen. */
const BAR_END = 0.2;

/**
 * What left the signal chain, and why (task 414, look of the approved mockup): damage and what a setting leaves out, the largest share
 * first, each with its bar and its count. Choosing a row opens its stage in the chain.
 */
export default function LossLogWidget({ id, options }: WidgetProps) {
  const { t, formatNumber, language } = useI18n();
  const view = useChain();
  const { monitor, setStage } = usePageData();
  const actions = usePageActions();
  const [filter, setFilter] = useState<Filter>(FILTERS.find((value) => value === options['filter']) ?? 'all');
  const head = (
    <WidgetHead place="extras">
      <div className="chain-segment" role="group" aria-label={t('chain.log.kind')}>
        {FILTERS.map((value) => (
          <button
            key={value}
            type="button"
            aria-pressed={filter === value}
            onClick={() => {
              setFilter(value);
              actions?.saveOptions(id, { filter: value });
            }}
          >
            {t(FILTER_KEYS[value])}
          </button>
        ))}
      </div>
    </WidgetHead>
  );
  if (view.status === 'loading') return <LoadingIndicator />;
  if (view.chain === null) {
    return (
      <>
        {head}
        <EmptyState icon={Waypoints} title={t(view.status === 'lost' ? 'chain.lostTitle' : 'chain.emptyTitle')}>
          {t(view.status === 'lost' ? 'chain.lostText' : 'chain.log.emptyText')}
        </EmptyState>
      </>
    );
  }
  const samples = monitor.status === 'ready' ? view.live('reception.sample_loss') : null;
  const taken = view.raw('receiver')?.in ?? null;
  const all: readonly Leak[] = [
    ...view.stages.flatMap((stage) => stage.leaks),
    ...(samples === null ? [] : [{ id: 'samples' as const, stage: 'receiver' as const, kind: 'lost' as const, count: samples, share: taken === null || taken + samples <= 0 ? null : samples / (taken + samples) }]),
  ];
  const asked = all.filter((leak) => filter === 'all' || (filter === 'lost') === (leak.kind === 'lost'));
  // Damage first, then what a setting leaves out, the largest share first.
  const shown = asked.filter((leak) => leak.count > 0).sort((a, b) => Number(a.kind === 'dropped') - Number(b.kind === 'dropped') || (b.share ?? -1) - (a.share ?? -1) || b.count - a.count);
  const names = new Intl.ListFormat(language, { type: 'conjunction' });
  // What counts nothing shares one row for each kind.
  const nothing = (['lost', 'dropped'] as const).flatMap((kind) => {
    const leaks = asked.filter((leak) => leak.count === 0 && leak.kind === kind);
    const [first] = leaks;
    return first === undefined ? [] : [{ first, name: names.format(leaks.map((leak, index) => {
      const own = t(`chain.log.name.${leak.id}` as TranslationKey);
      return index === 0 ? own : own.charAt(0).toLocaleLowerCase(language) + own.slice(1);
    })) }];
  });
  const percent = (share: number) => {
    const value = share * 100;
    // A share too small for two decimals is still not zero.
    if (value < 0.01) return `< ${formatNumber(0.01)} %`;
    const digits = value < 1 ? 2 : 1;
    return `${formatNumber(value, { minimumFractionDigits: digits, maximumFractionDigits: digits })} %`;
  };
  return (
    <>
      {head}
      <ul className="loss-log">
        {[...shown.map((leak) => ({ first: leak, name: t(`chain.log.name.${leak.id}` as TranslationKey) })), ...nothing].map(({ first: leak, name }) => {
          const bar = leak.count === 0 ? 0 : Math.max(1, Math.min(100, ((leak.share ?? 0) / BAR_END) * 100));
          return (
            <li key={`${leak.stage}-${leak.id}`}>
              <button
                type="button"
                className="loss-row"
                data-kind={leak.kind}
                onClick={() => {
                  setStage(leak.stage);
                  const chain = document.querySelector('[data-widget-type="signal-chain"], [data-widget-type="stage-detail"]');
                  chain?.scrollIntoView({ block: 'start' });
                }}
              >
                <span>
                  {name}
                  <span className="visually-hidden">, {t(leak.kind === 'lost' ? 'chain.key.lost' : 'chain.key.dropped')}</span>
                  <small>{leak.count === 0 ? t(leak.kind === 'lost' ? 'chain.log.nothing' : 'chain.log.noneDropped') : `${leak.share === null ? '' : `${percent(leak.share)} `}${t(`chain.log.of.${leak.id}` as TranslationKey)}`}</small>
                </span>
                <span className="loss-bar" data-none={leak.share === null || undefined} aria-hidden="true">
                  <i style={{ width: `${bar.toFixed(1)}%` }} />
                </span>
                <span className="loss-count">{formatNumber(leak.count)}</span>
              </button>
            </li>
          );
        })}
      </ul>
      <p className="loss-note">{asked.length === 0 ? t('chain.log.none') : t('chain.log.note')}</p>
    </>
  );
}
