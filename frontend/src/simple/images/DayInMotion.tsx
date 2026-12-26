// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';

import { downloadUrl, previewUrl } from '../../api/products';
import type { ProductItem } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { useI18n } from '../../i18n/useI18n';
import { FramePreloader } from '../../modules/image-animation/framePreloader';
import { isActive, useAnimationExport } from '../../modules/image-animation/useAnimationExport';
import { SimpleIcon } from '../icons';
import { useStation } from '../useStation';
import { clockOf, type Span } from './pictures';

const FRAME_MS = 190;
const VIDEO_FPS = 5;
const VIDEO_SIDE = 1024;
/** Two days of pictures would be too much for a phone. */
export const MOST_FRAMES = 60;

const reducedMotion = () => typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

/** The pictures of today one after the other. `frames` is fixed while it plays: a new picture does not start it again. */
export function useMotion(frames: readonly ProductItem[]) {
  const [loader] = useState(() => new FramePreloader({ maxFrames: MOST_FRAMES, urlOf: previewUrl }));
  useSyncExternalStore(loader.subscribe, loader.getVersion);
  const [index, setIndex] = useState(0);
  const [playing, setPlaying] = useState(() => !reducedMotion());
  useEffect(() => {
    loader.load(frames.map(({ id }) => id));
    return () => {
      loader.dispose();
    };
  }, [frames, loader]);
  const progress = loader.progress();
  const ready = frames.length > 0 && progress.total > 0 && progress.loaded + progress.missing === progress.total;
  useEffect(() => {
    if (!playing || !ready) return undefined;
    const timer = setInterval(() => {
      setIndex((now) => (now + 1) % frames.length);
    }, FRAME_MS);
    return () => {
      clearInterval(timer);
    };
  }, [frames.length, playing, ready]);
  const shown = frames[Math.min(index, frames.length - 1)] ?? null;
  return { loader, index, setIndex, playing, setPlaying, ready, progress, shown };
}
export type Motion = ReturnType<typeof useMotion>;

export function MotionPicture({ motion }: { readonly motion: Motion }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const bitmap = motion.shown === null ? null : motion.loader.bitmap(motion.shown.id);
  useEffect(() => {
    const element = canvas.current;
    if (element === null || bitmap === null) return;
    element.width = bitmap.width;
    element.height = bitmap.height;
    element.getContext('2d')?.drawImage(bitmap, 0, 0);
  }, [bitmap]);
  return <canvas ref={canvas} className="sm-disc" aria-hidden="true" />;
}

/** The time, the bar, play and pause, and the video. */
export function MotionControls({ frames, motion, span = 'today', onEnd }: { readonly frames: readonly ProductItem[]; readonly motion: Motion; readonly span?: Span; readonly onEnd: () => void }) {
  const { t, language } = useI18n();
  const { index, setIndex, playing, setPlaying, ready, progress, shown } = motion;
  const toggle = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    toggle.current?.focus({ preventScroll: true });
  }, []);
  // Beyond today the hour alone does not say which picture it is.
  const date = shown === null || span === 'today' ? '' : `${new Intl.DateTimeFormat(language, { day: '2-digit', month: '2-digit' }).format(new Date(shown.time))} `;
  const time = shown === null ? '' : `${date}${clockOf(shown.time)}`;
  return (
    <div className="sm-play">
      <div className="sm-play-row">
        <span className="sm-play-time">{time}</span>
        <input
          type="range"
          min={0}
          max={Math.max(0, frames.length - 1)}
          step={1}
          value={index}
          aria-label={t('simpleApp.pictures.timeOf')}
          aria-valuetext={time}
          onChange={(event) => {
            setPlaying(false);
            setIndex(Number(event.target.value));
          }}
        />
      </div>
      <div className="sm-play-row">
        <button
          ref={toggle}
          type="button"
          className="sm-btn sm-primary"
          onClick={() => {
            setPlaying(!playing);
          }}
        >
          <SimpleIcon name={playing ? 'pause' : 'play'} />
          <span>{t(playing ? 'simpleApp.pictures.pause' : 'simpleApp.pictures.play')}</span>
        </button>
        <VideoButton frames={frames} />
      </div>
      {!ready && (
        <p className="sm-hero-note" role="status">
          {t('simpleApp.pictures.loading', { done: progress.loaded + progress.missing, total: progress.total })}
        </p>
      )}
      <button type="button" className="sm-link" onClick={onEnd}>
        {t('simpleApp.pictures.backToNewest')}
      </button>
    </div>
  );
}

/** Asks the station for the video of the day and downloads it when it is made. */
function VideoButton({ frames }: { readonly frames: readonly ProductItem[] }) {
  const { t } = useI18n();
  const { services } = useStation();
  const { api } = services;
  const allowed = useCan('images.export');
  const capabilities = useRequest(useCallback((signal: AbortSignal) => (allowed ? api.getAnimationCapabilities({ signal }) : Promise.resolve(null)), [allowed, api]));
  const run = useAnimationExport(services);
  const { job, reset } = run;
  const link = useRef<HTMLAnchorElement>(null);
  const done = job?.state === 'done' ? job.productId : null;
  useEffect(() => {
    if (done === null) return;
    link.current?.click();
    reset();
  }, [done, reset]);
  const first = frames[0];
  const last = frames.at(-1);
  if (!allowed || first === undefined || last === undefined) return null;
  const busy = run.starting || isActive(job);
  const failed = run.startError !== null || job?.state === 'failed';
  const limits = capabilities.data?.limits;
  const make = () => {
    if (limits === undefined || first.satellite === null) return;
    const chosen = frames.slice(-limits.maxFrames);
    const from = chosen[0] ?? first;
    run.start({
      series: {
        satellite: first.satellite,
        productType: last.productType,
        channel: last.channel ?? undefined,
        region: last.region ?? undefined,
        rule: last.rule,
        from: from.time,
        to: new Date(Date.parse(last.time) + 1_000).toISOString(),
      },
      frameIds: chosen.map(({ id }) => id),
      fps: Math.min(Math.max(VIDEO_FPS, limits.fps.min), limits.fps.max),
      maxSide: Math.min(Math.max(VIDEO_SIDE, limits.maxSide.min), limits.maxSide.max),
      format: capabilities.data?.mp4.state === 'available' ? 'mp4' : 'gif',
    });
  };
  return (
    <>
      <button type="button" className="sm-btn" disabled={busy || limits === undefined || frames.length < 2} onClick={make}>
        <SimpleIcon name={busy ? 'working' : 'download'} />
        <span>
          {busy
            ? t('simpleApp.pictures.makingVideo', { done: job?.framesDone ?? 0, total: job?.framesTotal ?? frames.length })
            : t('simpleApp.pictures.downloadVideo')}
        </span>
      </button>
      {done !== null && (
        <a ref={link} href={downloadUrl(done)} download hidden>
          {t('simpleApp.pictures.downloadVideo')}
        </a>
      )}
      {failed && (
        <p className="sm-hero-note" role="alert">
          {t('simpleApp.pictures.videoFailed')}
        </p>
      )}
    </>
  );
}
