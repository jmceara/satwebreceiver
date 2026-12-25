// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import { useI18n } from '../../i18n/useI18n';
import { Earth } from './Earth';

/** Between two requests of a picture the station is still making. */
const RETRY_MS = 2_000;
const TRIES = 90;

interface Loaded {
  readonly src: string;
  readonly received: number;
  /** 0 while the size is not known. */
  readonly total: number;
  /** The whole picture, or the address itself when it cannot be read in pieces. */
  readonly url: string | null;
}

/** Reads `src` in pieces, so that how much has arrived can be told. */
function usePictureBytes(src: string): Loaded {
  const [state, setState] = useState<Loaded>({ src, received: 0, total: 0, url: null });
  useEffect(() => {
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    let object: string | null = null;
    const whole = () => {
      if (!abort.signal.aborted) setState({ src, received: 0, total: 0, url: src });
    };
    const read = async (left: number) => {
      try {
        const answer = await fetch(src, { signal: abort.signal });
        if (answer.status === 503 && left > 1) {
          timer = setTimeout(() => void read(left - 1), RETRY_MS);
          return;
        }
        if (!answer.ok || answer.body === null) {
          whole();
          return;
        }
        const total = Number(answer.headers.get('content-length') ?? 0);
        const reader = answer.body.getReader();
        const pieces: BlobPart[] = [];
        let received = 0;
        for (;;) {
          const piece = await reader.read();
          if (piece.done) break;
          pieces.push(piece.value);
          received += piece.value.byteLength;
          if (!abort.signal.aborted) setState({ src, received, total, url: null });
        }
        if (abort.signal.aborted) return;
        object = URL.createObjectURL(new Blob(pieces, { type: answer.headers.get('content-type') ?? 'image/jpeg' }));
        setState({ src, received, total, url: object });
      } catch {
        whole();
      }
    };
    void read(TRIES);
    return () => {
      abort.abort();
      clearTimeout(timer);
      if (object !== null) URL.revokeObjectURL(object);
    };
  }, [src]);
  return state.src === src ? state : { src, received: 0, total: 0, url: null };
}

/** The picture at `src`; while it arrives the light one of the card is shown, with what has arrived of the large one. */
export function LoadingPicture({ src, light }: { readonly src: string; readonly light: string }) {
  const { t, formatNumber } = useI18n();
  const { received, total, url } = usePictureBytes(src);
  if (url !== null) return <Earth src={url} />;
  const megabytes = (bytes: number) => formatNumber(bytes / 1e6, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const percent = total > 0 ? Math.min(100, Math.round((received / total) * 100)) : null;
  const text =
    received === 0
      ? t('simpleApp.pictures.viewerPreparing')
      : percent === null
        ? t('simpleApp.pictures.viewerLoadingSize', { done: megabytes(received) })
        : t('simpleApp.pictures.viewerLoading', { done: megabytes(received), total: megabytes(total), percent: formatNumber(percent) });
  return (
    <span className="sm-loading">
      <Earth src={light} />
      <span className="sm-loading-bar">
        <progress max={100} {...(percent === null ? {} : { value: percent })} aria-label={text} />
        <span>{text}</span>
      </span>
    </span>
  );
}
