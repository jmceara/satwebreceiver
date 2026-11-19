// SPDX-License-Identifier: GPL-3.0-or-later

import { ImageOff, Maximize, Minimize } from 'lucide-react';
import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type RefObject,
} from 'react';

import { useI18n } from '../i18n/useI18n';
import { Button } from './Button';
import { cx } from './cx';
import { Icon } from './Icon';
import { useImageContent, type ImageVariant } from './useImageContent';
import type { ViewController } from './useViewTransform';
import { useViewGestures } from './useViewGestures';
import { exceedsResolution, layerTransform, pixelAtPoint } from './viewTransform';
import { TileCanvas, useTiles, type TileSource } from './zoomTiles';

/** Whether the picture on screen is the stored original, a display rendition or the preview. */
export type ShownVariant = ImageVariant | 'preview';

/** What the viewer says about the image it has loaded. */
export interface LoadedImage {
  /** Whether the file is the stored original, a display rendition or the preview; `null` when not said. */
  readonly variant: ShownVariant | null;
  /** The size of the picture the browser shows, in pixels. */
  readonly width: number;
  readonly height: number;
}

export interface ImageViewerProps {
  /** Address of the image (`imageUrl` of `api/products`). */
  readonly src: string;
  /** The text alternative: built by the caller from the product information, already translated. */
  readonly alt: string;
  /** Called once the picture is shown, with what it is. */
  readonly onLoaded?: ((image: LoadedImage) => void) | undefined;
  /**
   * The view transform (task 091): zoom and pan of the picture and of the layers that follow it, driven
   * by mouse, touch and keyboard. Absent, the image is fitted to the area and not zoomable. The
   * controller (`useViewTransform`) is owned by the caller, so one controller can drive two viewers.
   * Zoom needs the size of the original in the controller (`view.image`).
   */
  readonly view?: ViewController | undefined;
  /**
   * Where the zoom tiles come from. With `view`, the viewer asks for the tile pyramid once the zoom
   * exceeds the picture it has, and draws the visible tiles over it.
   */
  readonly tiles?: TileSource | undefined;
  /** `src` is the preview (task 219): it is labelled so, and tiles take over when the zoom exceeds it. */
  readonly preview?: boolean | undefined;
  /** Shown instead of `src` when it cannot be made (the image has no preview): the full image content. */
  readonly fallbackSrc?: string | undefined;
  /** Previous and next image of the listing; `null` is "none": the shortcut does nothing. */
  readonly navigation?: { readonly previous: (() => void) | null; readonly next: (() => void) | null } | undefined;
  /**
   * A layer drawn over the picture and the zoom tiles and moved with them, in the pixels of the
   * original (task 094: the areas that were not received). With a zoomable view it is drawn above the
   * tiles, so nothing of the picture shows through it; without one it sits over the picture.
   */
  readonly overlay?: ReactNode;
  /**
   * A layer drawn over everything in the area, in screen pixels, not moved by the view: it follows the view itself
   * (task 246: the map lines are vectors drawn under the same transform, crisp at every zoom). It takes no pointer.
   */
  readonly stageOverlay?: ReactNode;
  /** Changes when the image may have changed on the server: it is loaded again, keeping the view (task 094). */
  readonly revision?: number | undefined;
  /** Extension point of tasks 172: a second picture drawn over the first (comparison). */
  readonly secondImage?: ReactNode;
  /** Controls of later tasks (zoom, navigation), placed beside the full-screen button. */
  readonly toolbar?: ReactNode;
  /** Replaces the name of the viewer region, already translated (the comparison names its two viewers). */
  readonly label?: string | undefined;
  /**
   * Called with the pixel of the original under the pointer (column and line from 0) as it moves, and
   * with `null` when it leaves the image or the picture (task 244). Needs `view` with the size of the
   * original. Pointer only: the keyboard has no pointer to follow.
   */
  readonly onPointer?: ((pixel: { readonly x: number; readonly y: number } | null) => void) | undefined;
  /** Replaces `fetch` (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait before a rendition that is not ready is asked for again, in milliseconds (tests). */
  readonly retryDelayMs?: number | undefined;
}

const SHORTCUT = 'f';
/** Keys of the viewer (documented in the user guide and in the help of the viewer). */
export const VIEWER_KEYS = {
  zoomIn: ['+', '='],
  zoomOut: ['-', '_'],
  fit: ['0'],
  actual: ['1'],
  previous: ['p'],
  next: ['n'],
  smoothing: ['s'],
} as const;
const ARROWS: Readonly<Record<string, readonly [-1 | 0 | 1, -1 | 0 | 1]>> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};
const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** The layer drawn at the original size of the image, centred in the area, then moved and scaled. */
function zoomLayerStyle(view: ViewController): CSSProperties | undefined {
  if (view.image === null) return undefined;
  return {
    width: view.image.width,
    height: view.image.height,
    left: '50%',
    top: '50%',
    marginLeft: -view.image.width / 2,
    marginTop: -view.image.height / 2,
    transform: layerTransform(view.view),
  };
}

function isTyping(target: EventTarget): boolean {
  return target instanceof HTMLElement && (/^(input|textarea|select)$/i.test(target.tagName) || target.isContentEditable);
}

/**
 * Full screen of one element: the browser capability when it exists, else the element expanded over
 * the layout. Focus stays inside while it is on (the button takes it) and goes back to where it was
 * on leaving; `Escape` leaves the expanded form (the browser handles it in native full screen).
 */
function useFullScreen(container: RefObject<HTMLDivElement | null>, button: RefObject<HTMLButtonElement | null>) {
  const [native, setNative] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const active = native || expanded;
  const returnFocus = useRef<HTMLElement | null>(null);
  const wasActive = useRef(false);

  useEffect(() => {
    const onChange = () => {
      setNative(document.fullscreenElement !== null && document.fullscreenElement === container.current);
    };
    document.addEventListener('fullscreenchange', onChange);
    return () => {
      document.removeEventListener('fullscreenchange', onChange);
    };
  }, [container]);

  // Focus: inside the viewer while it is full screen, back where it was when it ends.
  useEffect(() => {
    if (active) {
      button.current?.focus();
    } else if (wasActive.current) {
      const target = returnFocus.current?.isConnected === true ? returnFocus.current : button.current;
      target?.focus();
    }
    wasActive.current = active;
  }, [active, button]);

  // The expanded form covers the page: the page behind does not scroll.
  useEffect(() => {
    if (!expanded) return undefined;
    document.documentElement.classList.add('viewer-expanded-page');
    return () => {
      document.documentElement.classList.remove('viewer-expanded-page');
    };
  }, [expanded]);

  const enter = useCallback(() => {
    returnFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const element = container.current;
    if (element !== null && document.fullscreenEnabled && typeof element.requestFullscreen === 'function') {
      element.requestFullscreen().catch(() => {
        // Refused by the browser (or by a policy): the viewer is expanded over the layout instead.
        setExpanded(true);
      });
    } else {
      setExpanded(true);
    }
  }, [container]);

  const leave = useCallback(() => {
    if (document.fullscreenElement !== null && document.fullscreenElement === container.current) {
      void document.exitFullscreen();
    }
    setExpanded(false);
  }, [container]);

  return { active, expanded, toggle: active ? leave : enter, leave };
}

/**
 * The Image Viewer component (task 090), reused by the zoom, incomplete-image and comparison tasks.
 * It loads the image with its progress, shows it fitted to the available area with its proportion
 * kept (never cropped, never enlarged past its own pixels by this task), and says clearly when it
 * cannot: a progress state while it loads and an error state with a retry. The area behind the
 * picture is a neutral token, so the edges of an image are visible in both themes.
 *
 * Full screen has a button and the `F` key (while focus is inside the viewer); it uses the browser
 * capability and falls back to expanding the viewer over the layout. Leaving is always possible by
 * keyboard: `F`, `Escape` or the button.
 */
export function ImageViewer({
  src,
  alt,
  onLoaded,
  view,
  tiles,
  preview,
  fallbackSrc,
  navigation,
  overlay,
  stageOverlay,
  revision,
  secondImage,
  toolbar,
  label: regionLabel,
  onPointer,
  fetcher,
  retryDelayMs,
}: ImageViewerProps) {
  const { t, formatNumber } = useI18n();
  const [fellBack, setFellBack] = useState(false);
  const shownSrc = fellBack && fallbackSrc !== undefined ? fallbackSrc : src;
  const content = useImageContent(shownSrc, { fetcher, retryDelayMs, revision });
  const usingPreview = preview === true && !(fellBack && fallbackSrc !== undefined);
  // An image that has no preview is shown from its full content instead.
  if (
    !fellBack &&
    fallbackSrc !== undefined &&
    content.status === 'error' &&
    (content.code === 'image.rendition_unavailable' || content.notReady)
  ) {
    setFellBack(true);
  }
  const [natural, setNatural] = useState<number | null>(null);
  const zoomable = view !== undefined && view.image !== null;
  const stage = useRef<HTMLDivElement | null>(null);
  const setArea = view?.setArea;
  useEffect(() => {
    const element = stage.current;
    if (element === null || setArea === undefined) return undefined;
    const measure = () => {
      setArea({ width: element.clientWidth, height: element.clientHeight });
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [setArea]);
  useViewGestures(stage, view, zoomable && content.status === 'ready', navigation);
  const density = typeof window === 'undefined' || !(window.devicePixelRatio > 0) ? 1 : window.devicePixelRatio;
  const wantsTiles =
    view !== undefined &&
    view.image !== null &&
    natural !== null &&
    content.status === 'ready' &&
    exceedsResolution(view.view.scale, density, natural, view.image.width);
  const pyramid = useTiles(tiles, wantsTiles, view?.image ?? null, retryDelayMs);
  const container = useRef<HTMLDivElement | null>(null);
  const button = useRef<HTMLButtonElement | null>(null);
  const fullScreen = useFullScreen(container, button);
  const statusId = useId();

  /** Zoom, pan, smoothing and navigation keys; true when the key was one of them and did something. */
  const onViewKey = (event: KeyboardEvent<HTMLDivElement>): boolean => {
    const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
    const keys = (list: readonly string[]) => list.includes(key);
    if (keys(VIEWER_KEYS.previous) && navigation !== undefined) {
      navigation.previous?.();
      return navigation.previous !== null;
    }
    if (keys(VIEWER_KEYS.next) && navigation !== undefined) {
      navigation.next?.();
      return navigation.next !== null;
    }
    if (view === undefined || !zoomable || content.status !== 'ready') return false;
    if (keys(VIEWER_KEYS.zoomIn)) view.zoomIn();
    else if (keys(VIEWER_KEYS.zoomOut)) view.zoomOut();
    else if (keys(VIEWER_KEYS.fit)) view.fit();
    else if (keys(VIEWER_KEYS.actual)) view.actualSize();
    else if (keys(VIEWER_KEYS.smoothing)) view.setSmoothing(!view.smoothing);
    else if (key in ARROWS && !view.atFit) {
      // Arrows move the view over the image only while it is larger than the area, and only from the
      // area itself: the buttons of the toolbar keep their own keys.
      if (event.target !== stage.current && event.target !== container.current) return false;
      const [dx, dy] = ARROWS[key] ?? [0, 0];
      view.panStep(dx, dy);
    } else return false;
    return true;
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented) return;
    const target = event.target;
    const typing = isTyping(target);
    if (!typing && !event.ctrlKey && !event.metaKey && !event.altKey && event.key.toLowerCase() === SHORTCUT) {
      event.preventDefault();
      fullScreen.toggle();
      return;
    }
    if (!typing && !event.ctrlKey && !event.metaKey && !event.altKey && onViewKey(event)) {
      event.preventDefault();
      return;
    }
    if (fullScreen.expanded && event.key === 'Escape') {
      event.preventDefault();
      fullScreen.leave();
      return;
    }
    // The expanded form is a dialog over the page: Tab stays inside it.
    if (fullScreen.expanded && event.key === 'Tab' && container.current !== null) {
      const items = [...container.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
      const first = items[0];
      const last = items[items.length - 1];
      if (first === undefined || last === undefined) return;
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    }
  };

  const followPointer = (event: PointerEvent<HTMLDivElement>) => {
    if (onPointer === undefined || view === undefined || view.image === null || content.status !== 'ready') return;
    const rect = event.currentTarget.getBoundingClientRect();
    onPointer(
      pixelAtPoint(
        view.view,
        { x: event.clientX - rect.left - rect.width / 2, y: event.clientY - rect.top - rect.height / 2 },
        view.image,
      ),
    );
  };
  const label = fullScreen.active ? t('viewer.exitFullScreen') : t('viewer.fullScreen');
  const variant = content.status === 'ready' ? content.variant : null;
  const percent =
    content.status === 'loading' && content.total !== null
      ? Math.min(100, Math.round((content.loaded / content.total) * 100))
      : null;

  return (
    <div
      ref={container}
      className={cx('viewer', fullScreen.active && 'viewer-active', fullScreen.expanded && 'viewer-expanded')}
      role={fullScreen.expanded ? 'dialog' : 'group'}
      aria-modal={fullScreen.expanded ? true : undefined}
      aria-label={regionLabel ?? t('viewer.regionLabel')}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      data-variant={variant ?? undefined}
    >
      <div className="viewer-toolbar">
        <Button
          ref={button}
          variant="secondary"
          size="small"
          aria-pressed={fullScreen.active}
          aria-keyshortcuts={SHORTCUT.toUpperCase()}
          title={t('viewer.fullScreenHint', { label, key: SHORTCUT.toUpperCase() })}
          onClick={fullScreen.toggle}
        >
          <Icon icon={fullScreen.active ? Minimize : Maximize} />
          {label}
        </Button>
        {toolbar}
      </div>
      <div
        ref={stage}
        className={cx('viewer-stage', zoomable && 'viewer-stage-zoom')}
        aria-busy={content.status === 'loading'}
        aria-describedby={content.status === 'ready' ? undefined : statusId}
        tabIndex={zoomable && content.status === 'ready' ? 0 : undefined}
        role={zoomable && content.status === 'ready' ? 'group' : undefined}
        aria-label={zoomable && content.status === 'ready' ? t('viewer.zoom.group') : undefined}
        onPointerMove={onPointer === undefined ? undefined : followPointer}
        onPointerDown={onPointer === undefined ? undefined : followPointer}
        onPointerLeave={
          onPointer === undefined
            ? undefined
            : () => {
                onPointer(null);
              }
        }
      >
        {content.status === 'ready' && (
          <div
            className={cx('viewer-layer', zoomable && 'viewer-layer-zoom')}
            style={view !== undefined && zoomable ? zoomLayerStyle(view) : undefined}
          >
            <img
              className={cx('viewer-image', zoomable && 'viewer-image-zoom')}
              src={content.objectUrl}
              alt={alt}
              decoding="async"
              draggable={false}
              data-crisp={
                view !== undefined && !view.smoothing && view.view.scale * density >= 1 ? 'true' : undefined
              }
              onLoad={(event) => {
                setNatural(event.currentTarget.naturalWidth);
                onLoaded?.({
                  variant: usingPreview ? 'preview' : content.variant,
                  width: event.currentTarget.naturalWidth,
                  height: event.currentTarget.naturalHeight,
                });
              }}
            />
            {secondImage !== undefined && <div className="viewer-second">{secondImage}</div>}
            {overlay !== undefined && !zoomable && <div className="viewer-overlay">{overlay}</div>}
          </div>
        )}
        {content.status === 'ready' && view !== undefined && tiles !== undefined && pyramid.status === 'ready' && (
          <TileCanvas source={tiles} manifest={pyramid.manifest} view={view.view} area={view.area} smoothing={view.smoothing} />
        )}
        {content.status === 'ready' && overlay !== undefined && zoomable && (
          <div className="viewer-layer viewer-layer-zoom viewer-overlay-layer" style={zoomLayerStyle(view)}>
            <div className="viewer-overlay">{overlay}</div>
          </div>
        )}
        {content.status === 'ready' && stageOverlay}
        {content.status === 'ready' && pyramid.status === 'waiting' && (
          <p className="viewer-note" role="status">
            {t('viewer.zoom.tilesWaiting')}
          </p>
        )}
        {content.status === 'loading' && (
          <div className="viewer-state" role="status">
            <progress
              className="viewer-progress"
              max={100}
              {...(percent === null || content.preparing ? {} : { value: percent })}
              aria-label={t('viewer.loading')}
            />
            <span id={statusId}>
              {content.preparing
                ? t('viewer.preparing')
                : percent === null
                  ? t('viewer.loading')
                  : t('viewer.loadingProgress', { percent: formatNumber(percent) })}
            </span>
          </div>
        )}
        {content.status === 'error' && (
          <div className="viewer-state viewer-error" role="alert">
            <Icon icon={ImageOff} />
            <p className="viewer-error-title">{t('viewer.errorTitle')}</p>
            <p id={statusId}>
              {content.notReady
                ? t('viewer.errorNotReady')
                : content.code === 'image.rendition_unavailable'
                  ? t('viewer.errorUnavailable')
                  : content.code === 'image.not_an_image'
                    ? t('viewer.errorNotImage')
                    : t('viewer.errorGeneric')}
            </p>
            <Button size="small" onClick={content.reload}>
              {t('viewer.retry')}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
