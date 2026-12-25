// SPDX-License-Identifier: GPL-3.0-or-later

import { AudioWaveform, Binary, HardDrive, Image, Package, ShieldCheck, Usb, Waypoints, type LucideIcon } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from 'react';

import { EmptyState } from '../../../components/EmptyState';
import { Icon } from '../../../components/Icon';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import type { DrawnStage, Leak, StageId } from '../data/chain';
import { usePageData } from '../data/PageData';
import { ribbonOf, VERTICAL_BELOW, type StageBox } from '../data/ribbon';
import { useChain, type ChainView } from '../data/useChain';
import { StageDetail, stageNameKey } from './StageDetail';

const ICONS: Readonly<Record<StageId, LucideIcon>> = {
  receiver: Usb, demodulator: AudioWaveform, 'frame-sync': Binary, 'error-correction': ShieldCheck, packets: Package, images: Image, storage: HardDrive,
};
/** How each stage's signal looks as it moves: samples close together, files far apart (approved mockup). */
const FLOW: Readonly<Record<StageId, { readonly dash: string; readonly seconds: number }>> = {
  receiver: { dash: '2 4', seconds: 0.5 }, demodulator: { dash: '3 7', seconds: 0.7 }, 'frame-sync': { dash: '12 8', seconds: 1 }, 'error-correction': { dash: '12 8', seconds: 1 },
  packets: { dash: '7 13', seconds: 1.4 }, images: { dash: '9 34', seconds: 2.6 }, storage: { dash: '9 34', seconds: 2.6 },
};
/** The stage that is open before the person picks one: the packets, where a reception loses most. */
export const FIRST_STAGE: StageId = 'packets';

/** What is drawn leaving a stage: a kind of loss that never happened to a sample or a file is left to the detail. */
export function exitsOf(stage: DrawnStage): readonly Leak[] {
  return stage.leaks.filter((leak) => leak.count > 0 || (leak.id !== 'storageFailures' && leak.id !== 'other'));
}

/** The stage that is open, when the reception has it. */
export function openStage(view: ChainView, chosen: string | null): DrawnStage | undefined {
  return view.stages.find((stage) => stage.id === (chosen ?? FIRST_STAGE)) ?? view.stages[0];
}

function useStageFigure(view: ChainView): (stage: DrawnStage) => readonly [figure: string, unit: string] {
  const { t, formatNumber } = useI18n();
  const fixed = (value: number, digits: number) => formatNumber(value, { minimumFractionDigits: digits, maximumFractionDigits: digits });
  return (stage) => {
    if (!stage.counted) return ['', t('chain.notImplemented')];
    const total = (key: TranslationKey) => [stage.out === null ? '—' : formatNumber(stage.out), t(key)] as const;
    /** The rate, or what was counted so far while there is none. */
    const pace = (rate: TranslationKey, count: TranslationKey) => {
      const value = view.rate(stage.id);
      return value === null ? total(count) : ([fixed(value, 1), t(rate)] as const);
    };
    switch (stage.id) {
      case 'receiver': {
        const rate = view.chain?.running === true ? (view.live('pipeline.input_samples_per_second') ?? view.rate('receiver')) : null;
        return rate === null ? [stage.out === null ? '—' : fixed(stage.out / 1e6, 1), t('chain.figure.millionSamples')] : [fixed(rate / 1e6, 2), t('chain.figure.sampleRate')];
      }
      case 'demodulator': {
        const mer = view.chain?.running === true ? view.live('pipeline.mer_db') : null;
        const locked = view.live('pipeline.locked');
        return [mer === null ? '—' : fixed(mer, 2), t(locked === null ? 'chain.figure.mer' : locked === 1 ? 'chain.figure.merLocked' : 'chain.figure.merUnlocked')];
      }
      case 'frame-sync':
        return pace('chain.figure.framesFound', 'chain.figure.framesFoundTotal');
      case 'error-correction':
        return pace('chain.figure.framesDecoded', 'chain.figure.framesDecodedTotal');
      case 'packets':
        return pace('chain.figure.packets', 'chain.figure.packetsTotal');
      case 'images':
        return total('chain.figure.images');
      case 'storage':
        return total('chain.figure.stored');
    }
  };
}

interface Measured {
  readonly vertical: boolean;
  readonly boxes: readonly StageBox[];
}

function sameBoxes(a: Measured, b: Measured): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Where the stages and the texts of what left them are, read from the page after each drawing. */
function measure(chain: HTMLElement, vertical: boolean): Measured {
  const origin = chain.getBoundingClientRect();
  const boxes = [...chain.querySelectorAll<HTMLElement>('.chain-stage')].map((element): StageBox => {
    const rect = element.getBoundingClientRect();
    const room = element.querySelector('.chain-room')?.getBoundingClientRect();
    return {
      x: rect.left - origin.left, y: rect.top - origin.top, width: rect.width, height: rect.height, ribbonTop: (room?.top ?? rect.top) - origin.top,
      exits: [...element.querySelectorAll('.chain-exit')].map((exit) => {
        const box = exit.getBoundingClientRect();
        return { x: box.left - origin.left, y: box.top - origin.top, height: box.height };
      }),
    };
  });
  return { vertical, boxes };
}

function Chain({ view, chosen, onChoose, still }: { readonly view: ChainView; readonly chosen: StageId | undefined; readonly onChoose: (stage: StageId) => void; readonly still: boolean }) {
  const { t, formatNumber } = useI18n();
  const figureOf = useStageFigure(view);
  const host = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState<number | null>(null);
  const [measured, setMeasured] = useState<Measured>({ vertical: false, boxes: [] });
  const vertical = width !== null && width < VERTICAL_BELOW;
  useEffect(() => {
    const element = host.current;
    if (element === null) return undefined;
    setWidth(element.clientWidth);
    if (typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(() => {
      setWidth(element.clientWidth);
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);
  // The texts change with every message and may take another line: the ribbon follows where they really are.
  useLayoutEffect(() => {
    const element = host.current;
    if (element === null) return;
    const next = measure(element, vertical);
    setMeasured((before) => (sameBoxes(before, next) ? before : next));
  }, [vertical, width, view, t]);

  const { stages } = view;
  const last = Math.max(1, stages.length - 1);
  return (
    <div ref={host} className="chain" data-vertical={vertical || undefined} data-still={still || undefined} style={{ '--stages': stages.length } as CSSProperties}>
      <svg className="chain-flow" aria-hidden="true" focusable="false">
        {stages.map((stage, index) => {
          const box = measured.boxes[index];
          if (box === undefined || !stage.counted) return null;
          const ribbon = ribbonOf(box, exitsOf(stage), measured.vertical);
          const { dash, seconds } = FLOW[stage.id];
          const period = dash.split(' ').reduce((sum, part) => sum + Number(part), 0) * 4;
          return (
            <g key={stage.id} data-stage={stage.id}>
              <path d={ribbon.body} className="chain-ribbon" style={{ '--part': `${String(Math.round((index / last) * 100))}%` } as CSSProperties} />
              {ribbon.lanes.map((lane, at) => (
                <path key={at} d={lane} className="chain-lane" strokeDasharray={dash} strokeDashoffset={-at * 5} style={{ '--run': String(-period), animationDuration: `${String(seconds)}s` } as CSSProperties} />
              ))}
              {ribbon.exits.map((exit, at) => (
                <g key={at} className="chain-leak" data-kind={exit.kind}>
                  <path d={exit.line} fill="none" strokeWidth={exit.width} strokeDasharray={exit.dashed ? '4 4' : undefined} className="chain-leak-line" />
                  <path d={exit.head} className="chain-leak-head" />
                </g>
              ))}
            </g>
          );
        })}
      </svg>
      {stages.map((stage) => {
        const [figure, unit] = figureOf(stage);
        return (
          <button
            key={stage.id}
            type="button"
            className="chain-stage"
            data-stage={stage.id}
            aria-pressed={stage.id === chosen}
            onClick={() => {
              onChoose(stage.id);
            }}
          >
            <span className="chain-name">
              <Icon icon={ICONS[stage.id]} />
              {t(stageNameKey(stage.id))}
            </span>
            <span className="chain-figure">{figure}</span>
            <span className="chain-unit">{unit}</span>
            <span className="chain-room" />
            {exitsOf(stage).map((leak) => (
              <span key={leak.id} className="chain-exit" data-kind={leak.kind}>
                <b>{formatNumber(leak.count)}</b> {t(`chain.exit.${leak.id}` as TranslationKey)}
                {leak.share === null && leak.count > 0 && ` ${t('chain.noScale')}`}
              </span>
            ))}
          </button>
        );
      })}
    </div>
  );
}

/**
 * The way of the signal through the station (task 414, look of the approved mockup): each stage with its figure, a ribbon that narrows by
 * the share that left there, and the detail of the stage that is open. A stage the station does not count says so and has no ribbon.
 */
export default function SignalChainWidget() {
  const { t } = useI18n();
  const view = useChain();
  const { paused, stage: chosen, setStage } = usePageData();
  if (view.status === 'loading') return <LoadingIndicator />;
  const open = openStage(view, chosen);
  if (open === undefined) {
    return (
      <EmptyState icon={Waypoints} title={t(view.status === 'lost' ? 'chain.lostTitle' : 'chain.emptyTitle')}>
        {t(view.status === 'lost' ? 'chain.lostText' : 'chain.emptyText')}
      </EmptyState>
    );
  }
  return (
    <>
      <WidgetHead place="extras">
        <ul className="chain-keys" aria-label={t('chain.keys')}>
          <li data-kind="passed">{t('chain.key.passed')}</li>
          <li data-kind="lost">{t('chain.key.lost')}</li>
          <li data-kind="dropped">{t('chain.key.dropped')}</li>
        </ul>
      </WidgetHead>
      <WidgetHead place="suffix">{t(view.status === 'lost' ? 'chain.lostNote' : view.chain?.running === true ? 'chain.note' : 'chain.stoppedNote')}</WidgetHead>
      <Chain view={view} chosen={open.id} onChoose={setStage} still={paused || view.status === 'lost' || view.chain?.running !== true} />
      <StageDetail view={view} stage={open} />
    </>
  );
}
