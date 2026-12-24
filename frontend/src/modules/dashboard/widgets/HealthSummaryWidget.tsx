// SPDX-License-Identifier: GPL-3.0-or-later

import { Info } from 'lucide-react';
import { useId, useMemo, useState } from 'react';

import type { SeriesHistory } from '../../../api/metricsHistory';
import { Badge } from '../../../components/Badge';
import { Button } from '../../../components/Button';
import { Icon } from '../../../components/Icon';
import { useI18n } from '../../../i18n/useI18n';
import { thresholdState } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { computeHealth, FAIR_FROM, GOOD_FROM, REFERENCE_MER_DB, type HealthPartId } from '../data/healthScore';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate } from './HistoryGate';
import { liveValueOf } from './NumberCardWidget';

const PIPELINE_SERIES = ['pipeline.running', 'pipeline.packets_received', 'pipeline.packets_lost', 'pipeline.locked', 'pipeline.mer_db', 'pipeline.sync_losses'] as const;
const COMPUTER_SERIES = ['cpu.usage_percent', 'memory.used_percent', 'temperature.cpu_celsius', 'storage.volume0_used_percent', 'storage.volume1_used_percent', 'storage.volume2_used_percent'] as const;

const PART_LABELS: Readonly<Record<HealthPartId, 'health.part.loss' | 'health.part.lock' | 'health.part.margin' | 'health.part.sync' | 'health.part.computer'>> = {
  loss: 'health.part.loss',
  lock: 'health.part.lock',
  margin: 'health.part.margin',
  sync: 'health.part.sync',
  computer: 'health.part.computer',
};

function changeOf(answer: SeriesHistory | undefined): number | null {
  return answer?.summary.change ?? null;
}

function Body({ available }: { readonly available: ReadonlySet<string> }) {
  const { t, formatNumber } = useI18n();
  const labelOf = useSeriesLabel();
  const { monitor, catalogue } = usePageData();
  const names = useMemo(() => [...PIPELINE_SERIES, ...COMPUTER_SERIES].filter((name) => available.has(name)), [available]);
  const history = useHistory(names, '1h');
  const [open, setOpen] = useState(false);
  const explainId = useId();

  const answers = history.series;
  const live = (name: string): number | null => (monitor.status === 'ready' ? liveValueOf(monitor.measurement(name)) : null);
  const running = live('pipeline.running') ?? answers.get('pipeline.running')?.latest?.value ?? null;

  const computer = COMPUTER_SERIES.filter((name) => available.has(name)).map((name) => {
    const info = catalogue.status === 'ready' ? catalogue.byName.get(name) : undefined;
    const value = live(name) ?? answers.get(name)?.latest?.value ?? null;
    return { name, state: thresholdState(value, info?.thresholds ?? null) };
  });

  const result = computeHealth({
    running,
    packetsReceived: changeOf(answers.get('pipeline.packets_received')),
    packetsLost: changeOf(answers.get('pipeline.packets_lost')),
    lockedShare: answers.get('pipeline.locked')?.summary.mean ?? null,
    merDb: answers.get('pipeline.mer_db')?.summary.mean ?? null,
    syncLosses: changeOf(answers.get('pipeline.sync_losses')),
    computer: computer.flatMap((entry) => (entry.state === null ? [] : [entry.state])),
  });
  const waiting = history.status === 'idle' || (history.status === 'loading' && answers.size === 0);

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
