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
  type ReactNode,
  type RefObject,
} from 'react';

import { useI18n } from '../i18n/useI18n';
import { Button } from './Button';
import { cx } from './cx';
import { Icon } from './Icon';
import { useImageContent, type ImageVariant } from './useImageContent';

/**
 * How the image is placed in its area, for the zoom and pan of task 091: the picture is scaled by
 * `scale` around the centre of the area and then moved by `x` and `y` CSS pixels. The default is the
 * image fitted to the area, which is what this task shows.
 */
export interface ViewTransform {
  readonly scale: number;
  readonly x: number;
  readonly y: number;
}

/** What the viewer says about the image it has loaded. */
export interface LoadedImage {
  /** Whether the file is the stored original or a display rendition; `null` when the server did not say. */
  readonly variant: ImageVariant | null;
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
   * Extension point of tasks 091: a view transform applied to the picture (and to the layers that
   * follow it). Absent, the image is fitted to the area.
   */
  readonly transform?: ViewTransform | undefined;
  /** Extension point of tasks 094: a layer drawn over the picture and moved with it (the missing areas). */
  readonly overlay?: ReactNode;
  /** Extension point of tasks 172: a second picture drawn over the first (comparison). */
  readonly secondImage?: ReactNode;
  /** Controls of later tasks (zoom, navigation), placed beside the full-screen button. */
  readonly toolbar?: ReactNode;
  /** Replaces `fetch` (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait before a rendition that is not ready is asked for again, in milliseconds (tests). */
  readonly retryDelayMs?: number | undefined;
}

const SHORTCUT = 'f';
const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function layerStyle(transform: ViewTransform | undefined): CSSProperties | undefined {
  if (transform === undefined) return undefined;
  return { transform: `translate(${String(transform.x)}px, ${String(transform.y)}px) scale(${String(transform.scale)})` };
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
  transform,
  overlay,
  secondImage,
  toolbar,
  fetcher,
  retryDelayMs,
}: ImageViewerProps) {
  const { t, formatNumber } = useI18n();
  const content = useImageContent(src, { fetcher, retryDelayMs });
  const container = useRef<HTMLDivElement | null>(null);
  const button = useRef<HTMLButtonElement | null>(null);
  const fullScreen = useFullScreen(container, button);
  const statusId = useId();

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented) return;
    const target = event.target;
    const typing = target instanceof HTMLElement && /^(input|textarea|select)$/i.test(target.tagName);
    if (!typing && !event.ctrlKey && !event.metaKey && !event.altKey && event.key.toLowerCase() === SHORTCUT) {
      event.preventDefault();
      fullScreen.toggle();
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
      aria-label={t('viewer.regionLabel')}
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
      <div className="viewer-stage" aria-busy={content.status === 'loading'} aria-describedby={content.status === 'ready' ? undefined : statusId}>
        {content.status === 'ready' && (
          <div className="viewer-layer" style={layerStyle(transform)}>
            <img
              className="viewer-image"
              src={content.objectUrl}
              alt={alt}
              decoding="async"
              draggable={false}
              onLoad={(event) => {
                onLoaded?.({
                  variant: content.variant,
                  width: event.currentTarget.naturalWidth,
                  height: event.currentTarget.naturalHeight,
                });
              }}
            />
            {secondImage !== undefined && <div className="viewer-second">{secondImage}</div>}
            {overlay !== undefined && <div className="viewer-overlay">{overlay}</div>}
          </div>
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
