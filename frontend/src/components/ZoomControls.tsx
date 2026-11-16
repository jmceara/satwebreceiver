// SPDX-License-Identifier: GPL-3.0-or-later

import { Frame, Keyboard, ScanSearch, ZoomIn, ZoomOut } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';

import type { TranslationKey } from '../i18n/catalog';
import { useI18n } from '../i18n/useI18n';
import { Icon } from './Icon';
import { IconButton } from './IconButton';
import { Switch } from './Switch';
import type { ViewController } from './useViewTransform';

/** The keys of the help, in the order shown: the label key of the catalog and the keys. */
const HELP: readonly { readonly label: TranslationKey; readonly keys: string }[] = [
  { label: 'viewer.help.zoomIn', keys: '+' },
  { label: 'viewer.help.zoomOut', keys: '-' },
  { label: 'viewer.help.fit', keys: '0' },
  { label: 'viewer.help.actual', keys: '1' },
  { label: 'viewer.help.pan', keys: '← ↑ → ↓' },
  { label: 'viewer.help.previous', keys: 'P' },
  { label: 'viewer.help.next', keys: 'N' },
  { label: 'viewer.help.smoothing', keys: 'S' },
  { label: 'viewer.help.fullScreen', keys: 'F' },
];

/** The popover that lists the shortcuts of the viewer; `Escape` closes it and gives the focus back. */
function ShortcutHelp() {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement | null>(null);
  const panelId = useId();

  useEffect(() => {
    if (!open) return undefined;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        setOpen(false);
        button.current?.focus();
      }
    };
    document.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('keydown', onKey, true);
    };
  }, [open]);

  return (
    <div className="viewer-help">
      <IconButton
        ref={button}
        label={t('viewer.help.button')}
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={() => {
          setOpen((value) => !value);
        }}
      >
        <Icon icon={Keyboard} />
      </IconButton>
      {open && (
        <div className="viewer-help-panel" id={panelId} role="region" aria-label={t('viewer.help.title')}>
          <dl className="viewer-help-list">
            {HELP.map((item) => (
              <div key={item.label} className="viewer-help-row">
                <dt>{t(item.label)}</dt>
                <dd>
                  <kbd>{item.keys}</kbd>
                </dd>
              </div>
            ))}
          </dl>
          <p>{t('viewer.help.mouse')}</p>
          <p>{t('viewer.help.fields')}</p>
        </div>
      )}
    </div>
  );
}

/**
 * The zoom controls of the viewer: zoom in and out, fit, 100 %, the zoom as a percentage of the
 * original pixels (announced politely), the smoothing and keep-view choices, and the shortcut help.
 * Every control is a button or a switch with a name, so the whole viewer works by keyboard.
 */
export function ZoomControls({ view }: { readonly view: ViewController }) {
  const { t, formatNumber } = useI18n();
  const ready = view.image !== null;
  return (
    <div className="viewer-zoom" role="group" aria-label={t('viewer.zoom.group')}>
      <IconButton label={t('viewer.zoom.out')} disabled={!ready || view.atFit} onClick={view.zoomOut} aria-keyshortcuts="-">
        <Icon icon={ZoomOut} />
      </IconButton>
      <output className="viewer-zoom-level" aria-live="polite" title={t('viewer.zoom.level', { percent: formatNumber(view.percent) })}>
        {t('viewer.zoom.percent', { percent: formatNumber(view.percent) })}
      </output>
      <IconButton label={t('viewer.zoom.in')} disabled={!ready || view.atMax} onClick={view.zoomIn} aria-keyshortcuts="+">
        <Icon icon={ZoomIn} />
      </IconButton>
      <IconButton label={t('viewer.zoom.fit')} disabled={!ready || view.atFit} onClick={view.fit} aria-keyshortcuts="0">
        <Icon icon={Frame} />
      </IconButton>
      <IconButton label={t('viewer.zoom.actual')} disabled={!ready} onClick={view.actualSize} aria-keyshortcuts="1">
        <Icon icon={ScanSearch} />
      </IconButton>
      <Switch
        label={t('viewer.zoom.smoothing')}
        checked={view.smoothing}
        onChange={(event) => {
          view.setSmoothing(event.currentTarget.checked);
        }}
      />
      <Switch
        label={t('viewer.zoom.keepView')}
        checked={view.keepView}
        onChange={(event) => {
          view.setKeepView(event.currentTarget.checked);
        }}
      />
      <ShortcutHelp />
    </div>
  );
}
