// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowLeftRight } from 'lucide-react';
import { useId, useState, type CSSProperties, type ReactNode } from 'react';

import { imageUrl, IMAGE_SIDES } from '../api/products';
import type { CoverageRegion } from '../api/types';
import { useI18n } from '../i18n/useI18n';
import { Alert } from './Alert';
import { Button } from './Button';
import { cx } from './cx';
import { Icon } from './Icon';
import { ImageViewer } from './ImageViewer';
import { MissingAreasLegend, MissingAreasOverlay } from './MissingAreas';
import { useImageContent } from './useImageContent';
import type { ViewController } from './useViewTransform';
import { ZoomControls } from './ZoomControls';

/**
 * How two images are compared: next to each other, one over the other behind a divider, one at a time, or
 * one over the other with the opacity of the upper one set by a slider (a display opacity, no pixel operation).
 */
export type ComparatorMode = 'side' | 'swipe' | 'alternate' | 'fade';

/** The areas of an image that were not received (task 094). */
export interface ComparedGaps {
  readonly regions: readonly CoverageRegion[];
  readonly width: number;
  readonly height: number;
  /** Whether every missing area is in `regions`. */
  readonly complete: boolean;
}

/** One image of a comparison, by product identifier (any rendition of a product can be compared). */
export interface ComparedImage {
  readonly id: string;
  /** The letter that names the image (`A`, `B`); the text, not the color, tells the images apart. */
  readonly label: string;
  /** The text alternative, already translated, built by the caller from the product information. */
  readonly alt: string;
  /** The pixel size of the original; `null` where the index does not say (the picture is then only fitted). */
  readonly width: number | null;
  readonly height: number | null;
  /** The areas not received, when the image is incomplete. */
  readonly gaps?: ComparedGaps | null | undefined;
}

export interface ImageComparatorProps {
  /**
   * The images, today two. Side by side takes any number; swipe and alternate use the first two
   * (task 190 will compare a series). Fade uses the first two as well.
   */
  readonly images: readonly ComparedImage[];
  readonly mode: ComparatorMode;
  /**
   * One view controller per image (`useViewTransform`). Linked views are the same controller given
   * twice, so zoom and pan apply to both and no zoom or pan logic is repeated here. Swipe and
   * alternate use the first one: their images are drawn in the same layer.
   */
  readonly views: readonly ViewController[];
  /** Zoom and pan are one for both images (the controls are then shown once, in the first pane). */
  readonly linked: boolean;
  /** Swipe: the divider position, 0 to 100 % of the image width from the left. */
  readonly split: number;
  readonly onSplit: (percent: number) => void;
  /** Alternate: the index of the image shown. */
  readonly showing: number;
  readonly onShowing: (index: number) => void;
  /** Fade: how opaque the second image is over the first, 0 to 100 percent. */
  readonly opacity: number;
  readonly onOpacity: (percent: number) => void;
  /** Replaces `fetch` (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait before a rendition that is not ready is asked for again (tests). */
  readonly retryDelayMs?: number | undefined;
}

const FULL = IMAGE_SIDES.length;

/**
 * The size, by rank in `IMAGE_SIDES` (the last rank is the full content), that serves the zoom on
 * display for every image at once, so the images are always sharp alike (the resolution-on-demand rule
 * of task 091 applied to both in step). It only goes up, so zooming back never loads again.
 */
function useRank(views: readonly ViewController[]): number {
  const [rank, setRank] = useState(0);
  const density = typeof window === 'undefined' || !(window.devicePixelRatio > 0) ? 1 : window.devicePixelRatio;
  let wanted = 0;
  for (const view of views) {
    if (view.image === null || view.area.width <= 0) continue;
    const needed = view.view.scale * density * Math.max(view.image.width, view.image.height);
    const found = IMAGE_SIDES.findIndex((side) => side >= needed - 1e-6);
    wanted = Math.max(wanted, found < 0 ? FULL : found);
  }
  if (wanted > rank) setRank(wanted);
  return Math.max(rank, wanted);
}

function sourceOf(id: string, rank: number): string {
  const side = IMAGE_SIDES[rank];
  return side === undefined ? imageUrl(id) : imageUrl(id, side);
}

function hasGaps(image: ComparedImage): image is ComparedImage & { readonly gaps: ComparedGaps } {
  return image.gaps !== null && image.gaps !== undefined && image.gaps.regions.length > 0;
}

function overlayOf(image: ComparedImage, view: ViewController, pattern: boolean): ReactNode {
  if (!hasGaps(image)) return undefined;
  const { regions, width, height } = image.gaps;
  return (
    <div className="comparison-clip comparison-clip-a">
      <MissingAreasOverlay regions={regions} width={width} height={height} scale={view.view.scale} pattern={pattern} />
    </div>
  );
}

interface PartProps extends ImageComparatorProps {
  readonly pattern: boolean;
  readonly legend: ReactNode;
}

function SideBySide({ images, views, linked, pattern, legend, fetcher, retryDelayMs }: PartProps) {
  const { t } = useI18n();
  const rank = useRank(views);
  const view = views[0];
  if (view === undefined) return null;
  return (
    <div className="comparator comparator-side" data-linked={linked ? 'true' : 'false'}>
      <div className="comparison-sides">
        {images.map((image, index) => {
          const own = views[index] ?? view;
          return (
            <section key={image.id} className="comparison-pane" aria-label={t('comparison.imageLabel', { label: image.label })}>
              <p className="comparison-pane-title">{t('comparison.imageLabel', { label: image.label })}</p>
              <ImageViewer
                src={sourceOf(image.id, rank)}
                alt={image.alt}
                view={own}
                overlay={overlayOf(image, own, pattern)}
                label={t('comparison.viewerOf', { label: image.label })}
                toolbar={!linked || index === 0 ? <ZoomControls view={own} /> : undefined}
                fetcher={fetcher}
                retryDelayMs={retryDelayMs}
              />
            </section>
          );
        })}
      </div>
      {legend}
    </div>
  );
}

function Overlaid({ images, mode, views, split, onSplit, showing, onShowing, opacity, onOpacity, pattern, legend, fetcher, retryDelayMs }: PartProps) {
  const { t, formatNumber } = useI18n();
  const view = views[0];
  const first = images[0];
  const second = images[1];
  const rank = useRank(views.slice(0, 1));
  const sliderId = useId();
  const contentB = useImageContent(second === undefined ? '' : sourceOf(second.id, rank), { fetcher, retryDelayMs });
  if (view === undefined || first === undefined || second === undefined) return null;

  const layerB =
    contentB.status === 'ready' ? (
      <>
        <div
          className={cx('comparison-layer', mode === 'swipe' ? 'comparison-clip-b' : mode === 'fade' ? 'comparison-fade-b' : 'comparison-alt-b')}
          style={mode === 'fade' ? { opacity: opacity / 100 } : undefined}
        >
          <img
            className="comparison-image"
            src={contentB.objectUrl}
            alt={second.alt}
            decoding="async"
            draggable={false}
            data-crisp={!view.smoothing && view.view.scale >= 1 ? 'true' : undefined}
          />
          {hasGaps(second) && (
            <div className="comparison-overlay-b">
              <MissingAreasOverlay
                regions={second.gaps.regions}
                width={second.gaps.width}
                height={second.gaps.height}
                scale={view.view.scale}
                pattern={pattern}
              />
            </div>
          )}
        </div>
        {mode === 'swipe' && (
          <span className="comparison-divider" aria-hidden="true" style={{ width: `${String(2 / (view.view.scale > 0 ? view.view.scale : 1))}px` }} />
        )}
      </>
    ) : undefined;

  const shown = showing === 1 ? second : first;
  return (
    <div
      className={cx('comparator', mode === 'swipe' ? 'comparator-swipe' : mode === 'fade' ? 'comparator-fade' : 'comparator-alternate')}
      data-showing={showing === 1 ? 'b' : 'a'}
      style={{ '--split': `${String(split)}%` } as CSSProperties}
    >
      <div className="comparison-controls">
        {mode === 'swipe' ? (
          <div className="comparison-slider">
            <label htmlFor={sliderId}>{t('comparison.divider')}</label>
            <input
              id={sliderId}
              type="range"
              min={0}
              max={100}
              step={1}
              value={split}
              aria-valuetext={t('comparison.dividerValue', { percent: formatNumber(split), a: first.label, b: second.label })}
              onChange={(event) => {
                onSplit(Number(event.target.value));
              }}
            />
            <span className="comparison-slider-value">{t('comparison.percent', { percent: formatNumber(split) })}</span>
            <span className="comparison-slider-help">{t('comparison.swipeHelp', { a: first.label, b: second.label })}</span>
          </div>
        ) : mode === 'fade' ? (
          <div className="comparison-slider">
            <label htmlFor={sliderId}>{t('comparison.opacity', { label: second.label })}</label>
            <input
              id={sliderId}
              type="range"
              min={0}
              max={100}
              step={1}
              value={opacity}
              aria-valuetext={t('comparison.opacityValue', { percent: formatNumber(opacity), a: first.label, b: second.label })}
              onChange={(event) => {
                onOpacity(Number(event.target.value));
              }}
            />
            <span className="comparison-slider-value">{t('comparison.percent', { percent: formatNumber(opacity) })}</span>
            <span className="comparison-slider-help">{t('comparison.fadeHelp', { a: first.label, b: second.label })}</span>
          </div>
        ) : (
          <div className="comparison-alternate">
            <Button
              variant="secondary"
              onClick={() => {
                onShowing(showing === 1 ? 0 : 1);
              }}
            >
              <Icon icon={ArrowLeftRight} />
              {t('comparison.showOther', { label: showing === 1 ? first.label : second.label })}
            </Button>
            <p className="comparison-showing" role="status">
              {t('comparison.showing', { label: shown.label })}
            </p>
          </div>
        )}
      </div>
      <ImageViewer
        src={sourceOf(first.id, rank)}
        alt={first.alt}
        view={view}
        overlay={overlayOf(first, view, pattern)}
        secondImage={layerB}
        label={t('comparison.viewerBoth', { a: first.label, b: second.label })}
        toolbar={<ZoomControls view={view} />}
        fetcher={fetcher}
        retryDelayMs={retryDelayMs}
      />
      {contentB.status === 'loading' && (
        <p className="comparison-note" role="status">
          {t('comparison.loadingImage', { label: second.label })}
        </p>
      )}
      {contentB.status === 'error' && (
        <Alert tone="error" title={t('comparison.imageFailed', { label: second.label })}>
          <Button size="small" onClick={contentB.reload}>
            {t('viewer.retry')}
          </Button>
        </Alert>
      )}
      {legend}
    </div>
  );
}

/**
 * The Image Comparator (task 172): two images in four modes. Side by side shows each in its own
 * viewer (the same view controller drives both while they are linked); swipe draws B over A behind a
 * divider, alternate shows one of them at a time and fade draws B over A with an opacity set by a slider
 * (task 250: the opacity of the display, no pixel of either image is computed); the last three draw the
 * images in one layer of one viewer, so the caller offers them only for images of the same pixel size. The alignment is by
 * pixel position, never geographic. The images come by product identifier through the image content
 * endpoint, so an original and a derived version of it compare the same way.
 */
export function ImageComparator(props: ImageComparatorProps) {
  const { t } = useI18n();
  const [pattern, setPattern] = useState(true);
  const legend = props.images.filter(hasGaps).map((image) => (
    <section key={image.id} className="comparison-legend" aria-label={t('comparison.missingOf', { label: image.label })}>
      <p className="comparison-legend-title">{t('comparison.missingOf', { label: image.label })}</p>
      <MissingAreasLegend
        regions={image.gaps.regions}
        complete={image.gaps.complete}
        pattern={pattern}
        onTogglePattern={() => {
          setPattern((value) => !value);
        }}
      />
    </section>
  ));
  return props.mode !== 'side' && props.images.length >= 2 ? (
    <Overlaid {...props} pattern={pattern} legend={legend} />
  ) : (
    <SideBySide {...props} pattern={pattern} legend={legend} />
  );
}
