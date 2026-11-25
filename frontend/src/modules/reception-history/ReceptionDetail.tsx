// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowLeft, Download, FileX2, ImageOff } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { isApiClientError } from '../../api/errors';
import { validationReportUrl } from '../../api/receptionReport';
import type { Reception, ReceptionStatistics } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Pager } from '../../components/Pager';
import { StatGrid, StatTile } from '../../components/StatTile';
import { ThumbnailCard } from '../../components/ThumbnailCard';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { Duration, EndBadge, EndTime, PlaybackBadge } from './ReceptionTable';
import {
  PRODUCTS_PAGE_SIZE,
  type ReceptionServices,
  useNow,
  useReception,
  useReceptionProducts,
} from './useReceptionHistory';

/** Where the viewer is (the product is named in the address). */
const VIEWER_PATH = '/image-viewer';

const MEGA = 1_000_000;

/** A frequency or a rate in megahertz or megasamples per second, with the unit written out. */
function megaValue(value: number | null, unit: string) {
  return <Value value={value === null ? null : value / MEGA} unit={unit} />;
}

function Fact({ label, children }: { readonly label: string; readonly children: React.ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}

/** The configuration the reception ran with, as recorded when it started. */
function Configuration({ reception }: { readonly reception: Reception }) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const unknown = t('receptionHistory.unknown');
  const time = (iso: string | null) =>
    iso === null ? <Value value={null} /> : <time dateTime={iso}>{formatDateTime(new Date(iso), 'utc')}</time>;
  const versioned = (name: string, version: string | null) => (
    <>
      <code>{name}</code>
      {version !== null && <span className="reception-mono"> {version}</span>}
    </>
  );
  return (
    <dl className="reception-facts">
      <Fact label={t('receptionHistory.config.instance')}>
        <code>{reception.instance}</code>
      </Fact>
      <Fact label={t('receptionHistory.config.satellite')}>
        {reception.satellite === null ? (
          unknown
        ) : (
          <>
            {reception.satellite}
            {reception.satelliteVersion !== null && (
              <span className="reception-mono"> {t('receptionHistory.config.profileVersion', { version: reception.satelliteVersion })}</span>
            )}
          </>
        )}
      </Fact>
      <Fact label={t('receptionHistory.config.plugin')}>{versioned(reception.plugin, reception.pluginVersion)}</Fact>
      <Fact label={t('receptionHistory.config.pipeline')}>
        {versioned(reception.pipeline, reception.pipelineVersion)}
      </Fact>
      <Fact label={t('receptionHistory.config.source')}>
        {reception.source.playback ? t('receptionHistory.config.sourcePlayback') : t('receptionHistory.config.sourceDevice')}{' '}
        <code>{reception.source.id}</code>
      </Fact>
      {reception.source.model !== null && <Fact label={t('receptionHistory.config.model')}>{reception.source.model}</Fact>}
      {reception.source.serial !== null && (
        <Fact label={t('receptionHistory.config.serial')}>
          <code>{reception.source.serial}</code>
        </Fact>
      )}
      <Fact label={t('receptionHistory.config.frequency')}>{megaValue(reception.frequencyHz, 'MHz')}</Fact>
      <Fact label={t('receptionHistory.config.sampleRate')}>{megaValue(reception.sampleRateHz, 'MS/s')}</Fact>
      {reception.pass != null && (
        <Fact label={t('receptionHistory.config.pass')}>
          {t('receptionHistory.config.passValue', {
            elevation: formatNumber(reception.pass.maxElevationDeg, { maximumFractionDigits: 1 }),
          })}{' '}
          {time(reception.pass.aos)} – {time(reception.pass.los)}
        </Fact>
      )}
      <Fact label={t('receptionHistory.config.started')}>{time(reception.startedAt)}</Fact>
      <Fact label={t('receptionHistory.config.ended')}>
        <EndTime reception={reception} />
      </Fact>
      <Fact label={t('receptionHistory.config.result')}>
        <EndBadge reception={reception} />
        {reception.source.playback && <PlaybackBadge />}
      </Fact>
      {reception.lastCheckpointAt !== null && (
        <Fact label={t('receptionHistory.config.checkpoint')}>{time(reception.lastCheckpointAt)}</Fact>
      )}
    </dl>
  );
}

function Statistics({ statistics, reception, now }: { readonly statistics: ReceptionStatistics; readonly reception: Reception; readonly now: number }) {
  const { t } = useI18n();
  const quality = statistics.quality;
  const unit = quality?.indicator === 'mer_db' ? 'dB' : undefined;
  const tile = (label: string, value: number | null, unitText?: string) => (
    <StatTile label={label}>
      <Value value={value} unit={unitText} />
    </StatTile>
  );
  return (
    <>
      <StatGrid>
        <StatTile label={t('receptionHistory.stats.duration')}>
          <Duration reception={reception} now={now} />
        </StatTile>
        {tile(t('receptionHistory.stats.packetsReceived'), statistics.packetsReceived)}
        {tile(t('receptionHistory.stats.packetsLost'), statistics.packetsLost)}
        {tile(t('receptionHistory.stats.decodingErrors'), statistics.decodingErrors)}
        {tile(t('receptionHistory.stats.filesReconstructed'), statistics.filesReconstructed)}
        {tile(t('receptionHistory.stats.imagesReceived'), statistics.imagesReceived)}
        {tile(t('receptionHistory.stats.sampleLoss'), statistics.sampleLoss, 'samples')}
        {tile(t('receptionHistory.stats.bufferOverruns'), statistics.bufferOverruns, 'blocks')}
        {tile(t('receptionHistory.stats.qualityMin'), quality?.min ?? null, unit)}
        {tile(t('receptionHistory.stats.qualityAvg'), quality?.avg ?? null, unit)}
        {tile(t('receptionHistory.stats.qualityMax'), quality?.max ?? null, unit)}
      </StatGrid>
      {quality !== null && (
        <p className="reception-note-line">
          {t('receptionHistory.stats.qualityIndicator', { name: qualityName(t, quality.indicator) })}
        </p>
      )}
    </>
  );
}

/** The name of a signal indicator: the catalog knows the ones this version records, the others show their identifier. */
function qualityName(t: ReturnType<typeof useI18n>['t'], indicator: string): string {
  return indicator === 'mer_db' ? t('receptionHistory.indicator.mer_db') : indicator;
}

function Products({ services, id }: { readonly services: ReceptionServices; readonly id: string }) {
  const { t } = useI18n();
  const [page, setPage] = useState(1);
  const products = useReceptionProducts(services, id, page);
  if (products.status === 'loading') return <LoadingIndicator />;
  if (products.status === 'error') return <ErrorBlock error={products.error} onRetry={products.reload} />;
  const { list } = products;
  if (list.total === 0) {
    return (
      <EmptyState icon={ImageOff} title={t('receptionHistory.detail.productsEmpty')} />
    );
  }
  const pageCount = Math.max(1, Math.ceil(list.total / PRODUCTS_PAGE_SIZE));
  return (
    <>
      <p className="reception-note-line">{t('receptionHistory.detail.productsTotal', { count: list.total })}</p>
      <ul className="thumb-grid" aria-label={t('receptionHistory.detail.productsLabel')}>
        {list.items.map((product) => (
          <ThumbnailCard
            key={product.id}
            product={product}
            to={{ pathname: VIEWER_PATH, search: `?product=${product.id}` }}
          />
        ))}
      </ul>
      <Pager page={page} pageCount={pageCount} onPage={setPage} />
    </>
  );
}

interface ReceptionDetailPageProps {
  readonly services: ReceptionServices;
  readonly id: string;
  /** The address of the list this detail was reached from, with its filters and page. */
  readonly backTo: string;
}

/**
 * One reception: its configuration, its statistics as tiles (a value the pipeline does not provide is
 * "—", never zero), notes for an interrupted or failed one, and the products it received with their
 * thumbnails, each linking to the viewer. A reception in progress follows the `receptions.history`
 * channel.
 */
export function ReceptionDetailPage({ services, id, backTo }: ReceptionDetailPageProps) {
  const { t } = useI18n();
  const state = useReception(services, id);
  const running = state.status === 'ready' && state.detail.reception.inProgress;
  const now = useNow(running);
  const back = (
    <Link className="button button-secondary" to={backTo}>
      <Icon icon={ArrowLeft} />
      {t('receptionHistory.detail.back')}
    </Link>
  );
  if (state.status === 'loading') {
    return (
      <>
        <PageHeader title={t('modules.receptionHistory')} actions={back} />
        <LoadingIndicator />
      </>
    );
  }
  if (state.status === 'error') {
    const missing = isApiClientError(state.error) && state.error.status === 404;
    return (
      <>
        <PageHeader title={t('modules.receptionHistory')} actions={back} />
        {missing ? (
          <EmptyState icon={FileX2} title={t('receptionHistory.detail.notFoundTitle')}>
            {t('receptionHistory.detail.notFoundText')}
          </EmptyState>
        ) : (
          <ErrorBlock error={state.error} onRetry={state.reload} />
        )}
      </>
    );
  }
  const { reception } = state.detail;
  const clock = now + state.clockOffset;
  return (
    <>
      <PageHeader
        title={t('receptionHistory.detail.title', { satellite: reception.satellite ?? t('receptionHistory.unknown') })}
        actions={back}
      />
      {reception.endReason === 'interrupted' && (
        <Alert tone="attention" title={t('receptionHistory.end.interrupted')}>
          {t('receptionHistory.detail.interruptedNote')}
        </Alert>
      )}
      {reception.endReason === 'error' && reception.endDetail !== null && (
        <Alert tone="error" title={t('receptionHistory.end.error')}>
          {t('receptionHistory.detail.errorNote', { code: reception.endDetail })}
        </Alert>
      )}
      <Card>
        <CardHeader title={t('receptionHistory.detail.configuration')} />
        <CardBody>
          <Configuration reception={reception} />
        </CardBody>
      </Card>
      <Card>
        <CardHeader
          title={t('receptionHistory.detail.statistics')}
          actions={
            <a className="button" href={validationReportUrl(reception.id)} download title={t('receptionHistory.detail.validationReportHelp')}>
              <Icon icon={Download} />
              {t('receptionHistory.detail.validationReport')}
            </a>
          }
        />
        <CardBody>
          <p className="reception-note-line">{t('receptionHistory.detail.statisticsNote')}</p>
          <Statistics statistics={reception.statistics} reception={reception} now={clock} />
        </CardBody>
      </Card>
      <Card>
        <CardHeader title={t('receptionHistory.detail.products')} />
        <CardBody>
          <Products services={services} id={reception.id} />
        </CardBody>
      </Card>
    </>
  );
}
