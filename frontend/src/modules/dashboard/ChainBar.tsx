// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';
import type { DashboardStyle } from '../../shared/preferences';
import { usePipelines } from '../pipeline-manager/usePipelines';
import { worstLoss } from './data/chain';
import { usePageData } from './data/PageData';
import { useChain } from './data/useChain';
import { StyleChooser } from './StoryBar';
import { satelliteName } from './widgets/imageText';
import { receptionOf } from './widgets/receptionState';
import { useWidgetServices } from './widgets/services';

/** From this share on a loss is named in the sentence, one point in a hundred: less is said to be small. */
const NOTABLE_SHARE = 0.01;

/** What the station receives and what it loses most, in a sentence made of the figures of the chain. */
function useSentence(): readonly [lead: string, rest: string] {
  const { t, formatNumber } = useI18n();
  const { processing } = useWidgetServices();
  const pipelines = usePipelines(processing.pipelines);
  const view = useChain();
  if (pipelines.status !== 'ready') return ['\u00a0', ''];
  const { instances } = pipelines.list;
  const main = instances.find((entry) => entry.name === view.chain?.instance) ?? instances.find((entry) => entry.state.name === 'Running') ?? instances[0];
  const state = receptionOf(main, view.live('pipeline.locked'));
  const satellite = main === undefined ? '' : main.satellite === null ? main.name : satelliteName(main.satellite);
  if (state === 'none') return [t('chain.head.none'), t('chain.head.noneText')];
  if (state === 'stopped') return [t('chain.head.stopped', { satellite }), t('chain.head.stoppedText')];
  if (state === 'problem') return [t('chain.head.problem', { satellite }), t('chain.head.problemText')];
  if (state === 'searching') return [t('chain.head.searching', { satellite }), view.status === 'ready' ? t('chain.head.searchingText') : ''];
  const lead = t('chain.head.receiving', { satellite });
  const worst = worstLoss(view.stages);
  if (view.stages.length === 0) return [lead, t('chain.head.locked')];
  const dropped = view.stages.some((stage) => stage.leaks.some((leak) => leak.kind === 'dropped' && leak.count > 0));
  const share = worst?.share ?? 0;
  const loss =
    worst === null || share < NOTABLE_SHARE
      ? t(worst === null ? 'chain.head.nothingLost' : 'chain.head.littleLost')
      : t(worst.id === 'sequence_gap' ? 'chain.head.packetsLost' : worst.id === 'uncorrectable' ? 'chain.head.framesLost' : 'chain.head.otherLost', { share: `${formatNumber(share * 100, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} %` });
  return [lead, `${loss}${dropped ? ` ${t('chain.head.onPurpose')}` : ''}`];
}

/** The title of style C with the state of the reception in words, and the choice of style (task 414, look of the approved mockup). */
export function ChainTitle({ drawn }: { readonly drawn: DashboardStyle }) {
  const { t } = useI18n();
  const [lead, rest] = useSentence();
  const { monitor } = usePageData();
  return (
    <>
      <div className="chain-title">
        <h1>{t('modules.dashboard')}</h1>
        <p>
          <b>{lead}</b> {rest}
          {monitor.status === 'ready' && monitor.stale && ` ${t('chain.head.stale')}`}
        </p>
      </div>
      <StyleChooser drawn={drawn} />
    </>
  );
}
