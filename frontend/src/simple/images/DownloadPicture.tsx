// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState, type ReactNode } from 'react';

import { downloadUrl, previewUrl } from '../../api/products';
import type { ProductItem } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import { useMediaQuery } from '../../layout/useMediaQuery';
import { pictureName } from './sharePicture';

/** A telephone, held up or on its side: a finger and a small screen. */
const PHONE = '(pointer: coarse) and (max-width: 600px), (pointer: coarse) and (max-height: 500px)';
/** The station makes the smaller picture when it is first asked for. */
const RETRY_MS = 3_000;
const TRIES = 20;

export interface Download {
  /** `null` while the station is making the smaller picture. */
  readonly href: string | null;
  readonly name: string;
  /** Only when the smaller picture is the one downloaded. */
  readonly smallerBytes: number | null;
  readonly originalHref: string;
  readonly originalBytes: number;
}

/** The size of the smaller picture; `null` while it is being made and 0 when the station cannot make it. */
function useSmallerBytes(id: string, wanted: boolean): number | null {
  const [found, setFound] = useState<{ readonly id: string; readonly bytes: number } | null>(null);
  useEffect(() => {
    if (!wanted) return undefined;
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = async (left: number) => {
      let bytes = 0;
      let again = true;
      try {
        const answer = await fetch(previewUrl(id), { method: 'HEAD', signal: abort.signal });
        again = answer.status === 503;
        if (answer.ok) bytes = Number(answer.headers.get('content-length') ?? 0);
      } catch {
        // The network failed: asked again.
      }
      if (abort.signal.aborted) return;
      if (again && left > 1) timer = setTimeout(() => void ask(left - 1), RETRY_MS);
      else setFound({ id, bytes });
    };
    void ask(TRIES);
    return () => {
      abort.abort();
      clearTimeout(timer);
    };
  }, [id, wanted]);
  return found?.id === id ? found.bytes : null;
}

/** What *Download* gives: the original on a computer, a smaller picture on a telephone, when there is one. */
export function useDownload(picture: ProductItem): Download {
  const phone = useMediaQuery(PHONE);
  const bytes = useSmallerBytes(picture.id, phone);
  const original = { originalHref: downloadUrl(picture.id), originalBytes: picture.sizeBytes, name: '' };
  if (phone && bytes === null) return { ...original, href: null, smallerBytes: null };
  if (phone && bytes !== null && bytes > 0 && bytes < picture.sizeBytes)
    return { ...original, href: previewUrl(picture.id), name: pictureName(picture.time), smallerBytes: bytes };
  return { ...original, href: original.originalHref, smallerBytes: null };
}

export function DownloadLink({
  download,
  className,
  label,
  children,
}: {
  readonly download: Download;
  readonly className: string;
  readonly label?: string;
  readonly children: ReactNode;
}) {
  if (download.href === null)
    return (
      <button type="button" className={className} aria-label={label} disabled>
        {children}
      </button>
    );
  return (
    <a className={className} href={download.href} download={download.name} aria-label={label}>
      {children}
    </a>
  );
}

/** Below a download of the smaller picture: how large it is, and the original. */
export function OriginalNote({ download, className }: { readonly download: Download; readonly className: string }) {
  const { t, formatNumber } = useI18n();
  if (download.smallerBytes === null) return null;
  const size = (bytes: number) => {
    const megabytes = bytes / 1e6;
    return formatNumber(Math.max(0.1, megabytes), { maximumFractionDigits: megabytes < 10 ? 1 : 0 });
  };
  return (
    <p className={className}>
      <span>{t('simpleApp.pictures.smaller', { size: size(download.smallerBytes) })}</span>
      <a className="sm-link" href={download.originalHref} download="">
        {t('simpleApp.pictures.original', { size: size(download.originalBytes) })}
      </a>
    </p>
  );
}
