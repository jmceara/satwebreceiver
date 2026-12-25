// SPDX-License-Identifier: GPL-3.0-or-later

import { Info } from 'lucide-react';
import { useId, useState } from 'react';

import { Badge } from '../../../components/Badge';
import { Button } from '../../../components/Button';
import { Icon } from '../../../components/Icon';
import { useI18n } from '../../../i18n/useI18n';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { FAIR_FROM, GOOD_FROM, REFERENCE_MER_DB, type HealthPartId } from '../data/healthScore';
import { HistoryGate } from './HistoryGate';
import { useHealth } from './useHealth';

const PART_LABELS: Readonly<Record<HealthPartId, 'health.part.loss' | 'health.part.lock' | 'health.part.margin' | 'health.part.sync' | 'health.part.computer'>> = {
  loss: 'health.part.loss',
  lock: 'health.part.lock',
  margin: 'health.part.margin',
  sync: 'health.part.sync',
  computer: 'health.part.computer',
};

function Body({ available }: { readonly available: ReadonlySet<string> }) {
  const { t, formatNumber } = useI18n();
  const labelOf = useSeriesLabel();
  const { result, waiting, running, computer } = useHealth(available);
  const [open, setOpen] = useState(false);
  const explainId = useId();

  return (
    <div className="health">
      <div className="health-head">
        {result.score === null ? (
          <p className="health-score" aria-label={t('health.noScore')}>
            <span className="health-number">—</span>
          </p>
        ) : (
          <p className="health-score" data-band={result.band}>
            <span className="health-number">{formatNumber(result.score)}</span>
            <span className="health-of"> / 100</span>
          </p>
        )}
        <div className="health-meta">
          <Badge tone="attention">{t('health.estimate')}</Badge>
          {result.band !== null && <span className="health-band">{t(`health.band.${result.band}`)}</span>}
          <p className="health-note">
            {waiting
              ? t('health.loading')
              : result.reason === null
                ? t('health.basis')
                : t(`health.reason.${result.reason}`)}
          </p>
          {running !== null && running > 1 && <p className="health-note">{t('health.allPipelines', { count: running })}</p>}
        </div>
        <Button
          size="small"
          aria-expanded={open}
          aria-controls={explainId}
          onClick={() => {
            setOpen(!open);
          }}
        >
          <Icon icon={Info} />
          {t('health.explain')}
        </Button>
      </div>
      <ul className="health-parts" aria-label={t('health.parts')}>
        {result.parts.map((part) => (
          <li key={part.id} data-state={part.points === null ? 'none' : part.points === 0 ? 'ok' : 'attention'}>
            <span className="health-part-name">{t(PART_LABELS[part.id])}</span>
            <span className="health-part-state">
              {part.points === null ? t('health.notCounted') : part.points === 0 ? t('health.fine') : t('health.takes', { points: part.points })}
            </span>
          </li>
        ))}
      </ul>
      {computer.length > 0 && (
        <p className="health-computer">
          {computer.map((entry) => `${labelOf(entry.name)}: ${entry.state === null ? t('health.noThreshold') : t(`health.state.${entry.state}`)}`).join(' · ')}
        </p>
      )}
      <div id={explainId} className="health-explain" hidden={!open}>
        {open && (
          <>
            <p>{t('health.formula')}</p>
            <p>{t('health.formulaBands', { good: GOOD_FROM, fair: FAIR_FROM })}</p>
            <ul>
              <li>{t('health.how.loss')}</li>
              <li>{t('health.how.lock')}</li>
              <li>{t('health.how.margin', { reference: REFERENCE_MER_DB })}</li>
              <li>{t('health.how.sync')}</li>
              <li>{t('health.how.computer')}</li>
            </ul>
            <p>{t('health.how.notCounted')}</p>
            <p>{t('health.how.noAction')}</p>
          </>
        )}
      </div>
    </div>
  );
}

/**
 * The health summary (task 409): the parts of the proposed score with their state and one figure, always labelled as an
 * estimate, with an explanation of the formula. No score without a running pipeline or without data for loss and lock.
 */
export default function HealthSummaryWidget() {
  return <HistoryGate>{(catalogue) => <Body available={new Set(catalogue.list.series.map((entry) => entry.name))} />}</HistoryGate>;
}
