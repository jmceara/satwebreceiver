// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState, type ImgHTMLAttributes, type ReactNode } from 'react';

import { useI18n } from '../i18n/useI18n';
import { cx } from './cx';

/** A picture the station is still making is asked for again: soon at first, then every 4 s, for about ten minutes. */
const TRIES = 150;
const delayOf = (times: number) => Math.min(4_000, 1_000 * 2 ** times);

interface State {
  readonly src: string;
  /** 0 to 100; `null` while the size is not known. */
  readonly percent: number | null;
  readonly url: string | null;
}

interface ProgressPictureProps extends Omit<ImgHTMLAttributes<HTMLImageElement>, 'src' | 'onError' | 'loading'> {
  readonly src: string;
  /** Ask only when it comes near the screen. */
  readonly lazy?: boolean;
  /** Places the loading note where the picture will be. */
  readonly noteClassName?: string;
  /** Drawn behind the loading note. */
  readonly placeholder?: ReactNode;
  /** The picture will not come from this address. */
  readonly onError?: () => void;
}

/**
 * A picture that says how much of it has arrived until it is on the screen, and never shows another one meanwhile.
 * A picture the station is still making (`503`) or a visitor asking too often (`429`) is asked for again.
 */
export function ProgressPicture({ src, lazy = false, placeholder, noteClassName, onError, ...image }: ProgressPictureProps) {
  const { t, formatNumber } = useI18n();
  // An address already in memory has nothing left to arrive.
  const local = src.startsWith('blob:') || src.startsWith('data:');
  const [state, setState] = useState<State>({ src, percent: 0, url: null });
  const [near, setNear] = useState(!lazy || typeof IntersectionObserver === 'undefined');
  const note = useRef<HTMLSpanElement>(null);
  const failed = useRef(onError);
  useEffect(() => {
    failed.current = onError;
  });

  useEffect(() => {
    if (near || note.current === null) return undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) setNear(true);
      },
      // `scrollMargin` is what reaches into a page that scrolls inside a box; a browser without it loads on scrolling.
      { rootMargin: '1200px', scrollMargin: '1200px' },
    );
    observer.observe(note.current);
    return () => {
      observer.disconnect();
    };
  }, [near]);

  useEffect(() => {
    if (local || !near) return undefined;
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    let object: string | null = null;
    const read = async (times: number) => {
      try {
        const answer = await fetch(src, { signal: abort.signal });
        if ((answer.status === 503 || answer.status === 429) && times < TRIES) {
          const asked = Number(answer.headers.get('retry-after') ?? 0) * 1_000;
          timer = setTimeout(() => void read(times + 1), Math.max(delayOf(times), asked));
          return;
        }
        if (!answer.ok) throw new Error(String(answer.status));
        const total = Number(answer.headers.get('content-length') ?? 0);
        const pieces: BlobPart[] = [];
        const reader = answer.body?.getReader();
        if (reader === undefined) pieces.push(await answer.blob());
        else {
          let received = 0;
          for (;;) {
            const piece = await reader.read();
            if (piece.done) break;
            pieces.push(piece.value);
            received += piece.value.byteLength;
            const percent = total > 0 ? Math.min(100, Math.round((received / total) * 100)) : null;
            if (!abort.signal.aborted) setState({ src, percent, url: null });
          }
        }
        if (abort.signal.aborted) return;
        object = URL.createObjectURL(new Blob(pieces, { type: answer.headers.get('content-type') ?? 'image/jpeg' }));
        setState({ src, percent: 100, url: object });
      } catch {
        if (!abort.signal.aborted) failed.current?.();
      }
    };
    void read(0);
    return () => {
      abort.abort();
      clearTimeout(timer);
      if (object !== null) URL.revokeObjectURL(object);
    };
  }, [src, near, local]);

  const current: State = state.src === src ? state : { src, percent: 0, url: null };
  const url = local ? src : current.url;
  if (url !== null) return <img {...image} src={url} data-address={src} onError={onError} />;
  const text =
    current.percent === null
      ? t('simpleApp.loading')
      : t('pictureLoading', { percent: formatNumber(current.percent) });
  return (
    <span ref={note} className={cx('picture-loading', noteClassName)} role="status" data-address={src}>
      {placeholder}
      <span className="picture-loading-text">{text}</span>
    </span>
  );
}
