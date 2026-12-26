// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';

import { cardUrl, imageUrl, previewUrl } from '../../api/products';
import type { ProductItem } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import { satelliteName } from '../../modules/dashboard/widgets/imageText';
import { SimpleIcon } from '../icons';
import { useSimpleLayer } from '../layerContext';
import { DownloadLink, OriginalNote, useDownload } from './DownloadPicture';
import { LoadingPicture } from './LoadingPicture';
import { PictureClock } from './PictureClock';
import { clockOf, type Day } from './pictures';

const FOCUSABLE = 'button:not([disabled]), a[href]';

/** One picture over the whole screen, with the ones before and after it on the same day. */
export function PictureViewer({
  pictures,
  shown,
  day,
  inert,
  onShow,
  onShare,
  onClose,
}: {
  /** Oldest first. */
  readonly pictures: readonly ProductItem[];
  readonly shown: ProductItem;
  /** `null` for a picture older than yesterday. */
  readonly day: Day | null;
  /** The share question is over it. */
  readonly inert: boolean;
  readonly onShow: (picture: ProductItem) => void;
  readonly onShare: () => void;
  readonly onClose: () => void;
}) {
  const { t, language } = useI18n();
  const { host, cover, uncover } = useSimpleLayer();
  const box = useRef<HTMLDivElement>(null);
  const [zoom, setZoom] = useState(false);
  const download = useDownload(shown);
  useEffect(() => {
    cover(document.activeElement instanceof HTMLElement ? document.activeElement : null);
    box.current?.focus({ preventScroll: true });
    return uncover;
  }, [cover, uncover]);
  // The question that was over it is closed: the page stays covered and the focus comes back here.
  const was = useRef(inert);
  useEffect(() => {
    if (was.current && !inert) {
      cover(null);
      box.current?.querySelector<HTMLElement>('[data-share]')?.focus({ preventScroll: true });
    }
    was.current = inert;
  }, [cover, inert]);
  // Closer: the middle of the Earth and a little below it, not its empty corner.
  const frame = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const element = frame.current;
    if (!zoom || element === null) return;
    element.scrollLeft = (element.scrollWidth - element.clientWidth) * 0.55;
    element.scrollTop = (element.scrollHeight - element.clientHeight) * 0.6;
  }, [zoom]);
  if (host === null) return null;

  const name = satelliteName(shown.satellite ?? '');
  const at = pictures.findIndex((picture) => picture.id === shown.id);
  const previous = at > 0 ? pictures[at - 1] : undefined;
  const next = at >= 0 ? pictures[at + 1] : undefined;
  const date = day === null ? new Intl.DateTimeFormat(language, { day: '2-digit', month: '2-digit' }).format(new Date(shown.time)) : t(`simpleApp.pictures.${day}`);
  return createPortal(
    <div
      ref={box}
      className="sm-viewer"
      role="dialog"
      aria-modal="true"
      aria-label={t('simpleApp.pictures.viewer')}
      tabIndex={-1}
      inert={inert}
      onKeyDown={(event) => {
        if (event.key === 'Escape') onClose();
        else if (event.key === 'ArrowLeft' && !zoom && previous !== undefined) onShow(previous);
        else if (event.key === 'ArrowRight' && !zoom && next !== undefined) onShow(next);
        else if (event.key === 'Tab') {
          const stops = [...(box.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])];
          const edge = event.shiftKey ? stops[0] : stops.at(-1);
          if (document.activeElement !== edge && document.activeElement !== box.current) return;
          event.preventDefault();
          (event.shiftKey ? stops.at(-1) : stops[0])?.focus();
        }
      }}
    >
      <div className="sm-viewer-top">
        <b>{`${date}, ${clockOf(shown.time)}`}</b>
        <DownloadLink className="sm-icon-btn" download={download} label={t('simpleApp.pictures.download')}>
          <SimpleIcon name="download" />
        </DownloadLink>
        <button type="button" className="sm-icon-btn" data-share="" aria-label={t('simpleApp.pictures.share')} onClick={onShare}>
          <SimpleIcon name="share" />
        </button>
        <button type="button" className="sm-icon-btn" aria-label={t('common.close')} onClick={onClose}>
          <SimpleIcon name="close" />
        </button>
      </div>
      <PictureClock className="sm-clock sm-clock-viewer" time={shown.time} />
      <div ref={frame} className={`sm-viewer-picture${zoom ? ' sm-zoomed' : ''}`}>
        <button
          type="button"
          aria-label={t(zoom ? 'simpleApp.pictures.whole' : 'simpleApp.pictures.zoom')}
          onClick={() => {
            setZoom(!zoom);
          }}
        >
          <LoadingPicture src={zoom ? imageUrl(shown.id, 4096) : previewUrl(shown.id)} light={cardUrl(shown.id)} />
        </button>
      </div>
      <OriginalNote className="sm-original" download={download} />
      <div className="sm-viewer-foot">
        <button
          type="button"
          className="sm-icon-btn"
          aria-label={t('simpleApp.pictures.previous')}
          disabled={previous === undefined}
          onClick={() => {
            if (previous !== undefined) onShow(previous);
          }}
        >
          <SimpleIcon name="back" />
        </button>
        <span>{t('simpleApp.pictures.tapToZoom', { satellite: name.startsWith('GOES') ? `NOAA ${name}` : name })}</span>
        <button
          type="button"
          className="sm-icon-btn"
          aria-label={t('simpleApp.pictures.next')}
          disabled={next === undefined}
          onClick={() => {
            if (next !== undefined) onShow(next);
          }}
        >
          <SimpleIcon name="go" />
        </button>
      </div>
    </div>,
    host,
  );
}
