// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDownToLine, Play, X } from 'lucide-react';
import { useCallback, useState } from 'react';

import type { ApiClient } from '../api/client';
import {
  publicAnimationUrl,
  publicDownloadUrl,
  publicThumbnailUrl,
  type PublicGallery,
  type PublicProduct,
} from '../api/publicGallery';
import { useRequest } from '../api/useRequest';
import { Icon } from '../components/Icon';
import { ProgressPicture } from '../components/ProgressPicture';
import { useI18n } from '../i18n/useI18n';
import { ago, utcClock, lookOf } from './naming';
import { ProductRamp } from './ProductRamp';

/** Animations asked for at once: a line of a rule holds one or two, so a page is plenty. */
const ANIMATION_LIMIT = 24;

type AnimationsClient = Pick<ApiClient, 'getPublicProducts'>;

/** Whether the visitor asked the system for less motion: nothing then plays by itself. */
function reducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** The size of a file in MB, one decimal. */
function megabytes(bytes: number): string {
  return (bytes / (1024 * 1024)).toFixed(1);
}

/**
 * One animation: a card with the first frame, how long it runs and how many frames it has. Nothing but that picture loads
 * until the visitor opens the card; then the file plays in the card (a video with controls, or the GIF) and can be
 * downloaded. With reduced motion a video does not start by itself and a GIF waits for an explicit play.
 */
export function AnimationCard({
  item,
  label,
  now,
}: {
  readonly item: PublicProduct;
  readonly label: string;
  readonly now: number;
}) {
  const { t, language } = useI18n();
  const [opened, setOpened] = useState(false);
  const [playing, setPlaying] = useState(false);
  const video = item.format === 'mp4';
  const still = reducedMotion();
  const clock = utcClock(item.time, language);
  const facts = [
    item.durationMs !== undefined ? t('publicGallery.animationSeconds', { seconds: (item.durationMs / 1000).toFixed(1) }) : null,
    item.frameCount !== undefined ? t('publicGallery.animationFrames', { count: item.frameCount }) : null,
    item.sizeBytes !== undefined ? t('publicGallery.animationSize', { size: megabytes(item.sizeBytes) }) : null,
  ].filter((fact): fact is string => fact !== null);
  const open = () => {
    setOpened(true);
    setPlaying(!still);
  };
  return (
    <article className="pg-anim" aria-label={t('publicGallery.openAnimation', { product: label, time: clock })}>
      <div className="pg-anim-stage">
        {!opened && (
          <button type="button" className="pg-anim-open" aria-label={t('publicGallery.playAnimation', { product: label, time: clock })} onClick={open}>
            <ProgressPicture src={publicThumbnailUrl(item.id)} alt="" lazy decoding="async" />
            <span className="pg-anim-play" aria-hidden="true">
              <Icon icon={Play} />
            </span>
          </button>
        )}
        {opened && video && (
          <video
            className="pg-anim-media"
            src={publicAnimationUrl(item.id)}
            poster={publicThumbnailUrl(item.id)}
            controls
            loop
            muted
            playsInline
            preload="metadata"
            autoPlay={!still}
            aria-label={label}
          />
        )}
        {opened && !video && playing && <img className="pg-anim-media" src={publicAnimationUrl(item.id)} alt={label} decoding="async" />}
        {opened && !video && !playing && (
          <button
            type="button"
            className="pg-anim-open"
            aria-label={t('publicGallery.playAnimation', { product: label, time: clock })}
            onClick={() => {
              setPlaying(true);
            }}
          >
            <ProgressPicture src={publicThumbnailUrl(item.id)} alt="" decoding="async" />
            <span className="pg-anim-play" aria-hidden="true">
              <Icon icon={Play} />
            </span>
          </button>
        )}
      </div>
      <div className="pg-anim-body">
        <span className="pg-card-name">
          <ProductRamp look={lookOf(item.product)} />
          <span>{label}</span>
        </span>
        <span className="pg-card-row">
          <span className="pg-mono">{clock}</span>
          <span className="pg-muted">{ago(item.time, now, t)}</span>
        </span>
        {facts.length > 0 && <span className="pg-muted pg-anim-facts">{facts.join(' · ')}</span>}
        <span className="pg-anim-actions">
          <a className="button button-secondary" href={publicDownloadUrl(item.id)} download>
            <Icon icon={ArrowDownToLine} />
            {t('publicGallery.downloadAnimation')}
          </a>
          {opened && (
            <button
              type="button"
              className="button button-secondary"
              onClick={() => {
                setOpened(false);
                setPlaying(false);
              }}
            >
              <Icon icon={X} />
              {t('publicGallery.closeAnimation')}
            </button>
          )}
        </span>
      </div>
    </article>
  );
}

/**
 * The animations the automatic rules make, as the administrator published them (task 392, ADR-036): a card for each,
 * newest first. Nothing is shown (not even the heading) when the gallery publishes no animation, or none exists yet or
 * while they load.
 */
export function PublicAnimations({
  api,
  gallery,
  selectors,
  name,
  now,
}: {
  readonly api: AnimationsClient;
  readonly gallery: PublicGallery;
  readonly selectors: readonly string[];
  readonly name: (product: PublicProduct) => string;
  readonly now: number;
}) {
  const { t } = useI18n();
  const load = useCallback(
    (signal: AbortSignal) => api.getPublicProducts({ products: selectors, limit: ANIMATION_LIMIT }, { signal }),
    [api, selectors],
  );
  const request = useRequest(load);
  const items = (request.data?.items ?? []).filter((item) => item.kind === 'animation');
  if (selectors.length === 0 || gallery.products.length === 0) return null;
  if (items.length === 0 && request.status !== 'error') return null;
  return (
    <section className="pg-wrap pg-block" aria-labelledby="pg-anim-title">
      <div className="pg-section-head">
        <div>
          <h2 id="pg-anim-title">{t('publicGallery.animationsTitle')}</h2>
          <p>{t('publicGallery.animationsText')}</p>
        </div>
      </div>
      {request.status === 'error' && (
        <p className="pg-error" role="alert">
          {t('publicGallery.loadFailed')}
        </p>
      )}
      <div className="pg-anims">
        {items.map((item) => (
          <AnimationCard key={item.id} item={item} label={name(item)} now={now} />
        ))}
      </div>
    </section>
  );
}
