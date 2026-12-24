// SPDX-License-Identifier: GPL-3.0-or-later

import { Check, CircleAlert, CircleDashed, CirclePause } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link } from 'react-router';

import { previewUrl } from '../../../api/products';
import type { Measurement, PipelineSummary, ProductItem } from '../../../api/types';
import { useCan } from '../../../app/permissions';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { Icon } from '../../../components/Icon';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { contentUrl } from '../../../components/ThumbnailCard';
import { Value } from '../../../components/Value';
import { useI18n } from '../../../i18n/useI18n';
import { formatWithUnit } from '../../../shared/charts/historyModel';
import { ageMinutes, relativeParts } from '../../latest-images/age';
import { PipelineStateBadge, useReasonText } from '../../pipeline-manager/PipelineState';
import { usePipelines } from '../../pipeline-manager/usePipelines';
import { usePageData } from '../data/PageData';
import { useSystemOverview } from '../useSystemOverview';
import { satelliteName, useImageName, useNow, useShortTime } from './imageText';
import { useNewestImages } from './newestImages';
import { liveValueOf } from './NumberCardWidget';
import { useWidgetServices } from './services';

const SECONDS_PER_DAY = 86_400;
/** Waits before a picture that is not ready is asked for again, and how many times. */
const PICTURE_RETRY_MS = 4_000;
const PICTURE_RETRIES = 3;

/** The time the station has been up, as the General block writes it. */
export function useUptimeText(): (seconds: number) => string {
  const { t } = useI18n();
  return (seconds) => {
    const days = Math.floor(seconds / SECONDS_PER_DAY);
    const rest = seconds % SECONDS_PER_DAY;
    const clock = [Math.floor(rest / 3600), Math.floor((rest % 3600) / 60), rest % 60].map((part) => String(part).padStart(2, '0')).join(':');
    return days > 0 ? t('dashboard.uptimeWithDays', { days, time: clock }) : clock;
  };
}

/** The picture behind the story: the preview of the image, else the image itself. With neither the story stays on its dark ground. */
function Picture({ product }: { readonly product: ProductItem }) {
  const [attempt, setAttempt] = useState(0);
  const [waiting, setWaiting] = useState(false);
  const [state, setState] = useState<'preview' | 'original' | 'none'>('preview');
  useEffect(() => {
    if (!waiting) return undefined;
    const timer = window.setTimeout(() => {
      setAttempt((count) => count + 1);
      setWaiting(false);
    }, PICTURE_RETRY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [waiting]);
  if (state === 'none' || waiting) return <div className="story-picture" />;
  const preview = `${previewUrl(product.id)}${attempt === 0 ? '' : `?retry=${String(attempt)}`}`;
  return (
    <img
      className="story-picture"
      src={state === 'original' ? contentUrl(product.id) : preview}
      alt=""
      decoding="async"
      onError={() => {
        if (state === 'original') setState('none');
        else if (attempt < PICTURE_RETRIES) setWaiting(true);
        else setState('original');
      }}
    />
  );
}

type Reception = 'none' | 'stopped' | 'locked' | 'searching' | 'problem';

/** What the station is doing, from the state of the pipeline and the lock the demodulator reports. */
export function receptionOf(instance: PipelineSummary | undefined, locked: number | null): Reception {
  if (instance === undefined) return 'none';
  const { name } = instance.state;
  if (name === 'Error' || name === 'Warning') return locked === 1 ? 'locked' : 'problem';
  if (name === 'Stopped' || name === 'Available') return 'stopped';
  return locked === 1 ? 'locked' : 'searching';
}

const RECEPTION_ICONS = { none: CircleDashed, stopped: CirclePause, locked: Check, searching: CircleDashed, problem: CircleAlert } as const;

/**
 * The story of the station (task 410, look of the approved mockup): the newest image, or the one picked in the strip, behind what the
 * station is receiving now, when the last image came, and three figures. Every figure is read from the station; a figure
 * without a source is a dash. The image is shown only to a person who may see images. Dark in both themes, as the image areas are.
 */
export default function StationStoryWidget() {
  const { t, language, formatDateTime, formatNumber } = useI18n();
  const { processing, overview } = useWidgetServices();
  const canImages = useCan('images.view');
  const pipelines = usePipelines(processing.pipelines);
  const system = useSystemOverview(overview);
  const { monitor, featured, setHasStory } = usePageData();
  const newest = useNewestImages(1, canImages);
  const uptimeText = useUptimeText();
  const nameOf = useImageName();
  const shortTime = useShortTime();
  const reasonText = useReasonText();
  const now = useNow();

  useEffect(() => {
    setHasStory(canImages);
    return () => {
      setHasStory(false);
    };
  }, [canImages, setHasStory]);

  if (pipelines.status === 'loading') return <LoadingIndicator />;
  if (pipelines.status === 'error') return <ErrorBlock error={pipelines.error} onRetry={pipelines.reload} />;

  const { instances } = pipelines.list;
  const working = instances.filter((instance) => instance.state.name !== 'Stopped' && instance.state.name !== 'Available');
  const main = working[0] ?? instances[0];
  const others = instances.filter((instance) => instance !== main);
  const measurement = (name: string) => (monitor.status === 'ready' ? monitor.measurement(name) : undefined);
  const stale = monitor.status === 'ready' && monitor.stale;
  const lock = measurement('pipeline.locked');
  const reception = receptionOf(main, lock !== undefined && lock.provenance !== 'unavailable' && typeof lock.value === 'number' && !stale ? lock.value : null);
  const satellite = main === undefined ? '' : satelliteName(main.satellite ?? main.name);
  const reason = main?.state.reason ?? null;

  const latest = newest.status === 'ready' ? newest.items[0] : undefined;
  const shown = featured ?? latest;
  const relative = (product: ProductItem) => {
    const age = ageMinutes(product.time, now);
    const parts = relativeParts(age);
    return age < 1 ? t('latestImages.justNow') : new Intl.RelativeTimeFormat(language, { numeric: 'always' }).format(-parts.value, parts.unit);
  };
  const figure = (entry: Measurement | undefined, unit: string) => {
    const value = liveValueOf(entry);
    return value === null ? null : formatWithUnit(value, unit, formatNumber);
  };
  const images = measurement('pipeline.images_received');
  const mer = measurement('pipeline.mer_db');

  return (
    <div className="story" data-reception={reception}>
      {canImages && shown !== undefined && <Picture key={shown.id} product={shown} />}
      <div className="story-now">
        <p className="story-pill" role="status">
          <Icon icon={RECEPTION_ICONS[reception]} />
          {t(`stationStory.pill.${reception}`, { satellite })}
        </p>
        <h3>{t(`stationStory.heading.${reception}`, { satellite })}</h3>
        {(reception === 'problem' || reception === 'searching') && reason !== null && <p>{reasonText(reason)}</p>}
        {!canImages ? null : newest.status === 'loading' ? (
          <p>{t('dashboardHeader.loading')}</p>
        ) : newest.status === 'error' ? (
          <p>{t('stationStory.imageError')}</p>
        ) : shown === undefined || latest === undefined ? (
          <p>
            <b>{t('stationStory.noImageTitle')}</b>. {t('stationStory.noImageText')}
          </p>
        ) : (
          <p>
            {t('stationStory.lastImage')} <b>{relative(latest)}</b>.{' '}
            <time className="story-caption" dateTime={shown.time} title={formatDateTime(new Date(shown.time), 'utc')}>
              {t('stationStory.shown', { name: nameOf(shown), time: shortTime(shown.time, now) })}
            </time>
          </p>
        )}
        {others.length > 0 && (
          <ul className="story-others" aria-label={t('stationStory.pipelines')}>
            {others.slice(0, 2).map((instance) => (
              <li key={instance.name}>
                {satelliteName(instance.satellite ?? instance.name)} <PipelineStateBadge state={instance.state} />
              </li>
            ))}
            {others.length > 2 && <li>{t('stationStory.more', { count: others.length - 2 })}</li>}
          </ul>
        )}
        <div className="story-actions">
          {canImages && shown !== undefined && (
            <Link className="button story-primary" to={{ pathname: '/image-viewer', search: `?product=${encodeURIComponent(shown.id)}` }} aria-label={t('stationStory.viewNamed', { name: nameOf(shown) })}>
              {t('stationStory.viewImage')}
            </Link>
          )}
          {canImages && (
            <Link className="button" to="/image-gallery">
              {t('stationStory.openGallery')}
            </Link>
          )}
          {(reception === 'none' || reception === 'stopped') && (
            <Link className="button" to="/pipeline-manager">
              {t('dashboard.processingManager')}
            </Link>
          )}
        </div>
      </div>
      <dl className="story-numbers">
        <div>
          <dt>{t('stationStory.images')}</dt>
          <dd>
            <Value value={figure(images, 'count')} stale={stale} />
          </dd>
        </div>
        <div>
          <dt>{t('stationStory.up')}</dt>
          <dd>
            <Value value={system.status === 'ready' ? uptimeText(system.uptimeSeconds) : null} stale={system.status === 'ready' ? system.stale : false} />
          </dd>
        </div>
        <div>
          <dt>{t(mer?.provenance === 'estimate' ? 'stationStory.merEstimated' : 'stationStory.mer')}</dt>
          <dd>
            <Value value={figure(mer, 'dB')} stale={stale} />
          </dd>
        </div>
      </dl>
    </div>
  );
}
