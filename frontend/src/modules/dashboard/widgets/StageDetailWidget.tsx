// SPDX-License-Identifier: GPL-3.0-or-later

import { Waypoints } from 'lucide-react';

import { EmptyState } from '../../../components/EmptyState';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useI18n } from '../../../i18n/useI18n';
import { STAGE_IDS } from '../data/chain';
import { usePageData } from '../data/PageData';
import { useChain } from '../data/useChain';
import { openStage } from './SignalChainWidget';
import { StageDetail, stageNameKey } from './StageDetail';

/** The figures and the charts of one stage alone (task 414), for a page that does not have the whole chain. */
export default function StageDetailWidget() {
  const { t } = useI18n();
  const view = useChain();
  const { stage: chosen, setStage } = usePageData();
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
      <div className="stage-tabs" role="group" aria-label={t('chain.choose')}>
        {STAGE_IDS.filter((id) => view.stages.some((stage) => stage.id === id)).map((id) => (
          <button
            key={id}
            type="button"
            aria-pressed={id === open.id}
            onClick={() => {
              setStage(id);
            }}
          >
            {t(stageNameKey(id))}
          </button>
        ))}
      </div>
      <StageDetail view={view} stage={open} height={160} />
    </>
  );
}
