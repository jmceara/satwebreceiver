// SPDX-License-Identifier: GPL-3.0-or-later

import { X } from 'lucide-react';
import type { ReactNode } from 'react';

import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { useFieldSession } from './useFieldSession';
import { useWakeLock, type WakeRequest } from './useWakeLock';

/** The two modes of the full-screen view. */
export type FieldMode = 'point' | 'signal';

interface FieldViewProps {
  readonly mode: FieldMode;
  /** Switches the mode inside the view. */
  readonly onMode: (mode: FieldMode) => void;
  /** Leaves the view. */
  readonly onExit: () => void;
  /** The satellite and the receiver, as one short line. */
  readonly subtitle: string;
  /** The one icon button of the top bar. */
  readonly action?: ReactNode;
  /** What stays at the bottom while the content scrolls (the gain and the record button of the Signal mode). */
  readonly dock?: ReactNode;
  /** A bottom sheet (`FieldSheet`), shown over the view. */
  readonly sheet?: ReactNode;
  /** Asks the browser to keep the screen on; `null` when it cannot. */
  readonly wake: WakeRequest;
  readonly children: ReactNode;
}

/**
 * The shell of the full-screen field modes of the phone (tasks 334 and 335, ADR-038 decision 9): a dark layer that
 * covers the whole screen, with no application menu or header. A top bar (X, the satellite and receiver, one icon
 * button), the *1 · Point / 2 · Signal* control, the content, and the state of the screen lock. The Fullscreen API and
 * the history entry for the back gesture are managed by `useFieldSession`.
 */
export function FieldView({ mode, onMode, onExit, subtitle, action, dock, sheet, wake, children }: FieldViewProps) {
  const { t } = useI18n();
  useFieldSession(onExit);
  const lock = useWakeLock(wake);
  return (
    <div className="field-view" data-testid="field-view" role="region" aria-label={t('antennaAlignment.fieldView.label')}>
      <div className="field-view-main">
        <div className="field-view-bar">
          <button type="button" className="field-view-icon" aria-label={t('antennaAlignment.fieldView.exit')} title={t('antennaAlignment.fieldView.exit')} onClick={onExit} data-testid="field-view-exit">
            <Icon icon={X} />
          </button>
          <p className="field-view-subtitle" data-testid="field-view-subtitle">
            {subtitle}
          </p>
          <div className="field-view-action">{action}</div>
        </div>
        <div className="field-view-modes" role="group" aria-label={t('antennaAlignment.fieldView.modes')}>
          {(['point', 'signal'] as const).map((id) => (
            <button
              key={id}
              type="button"
              className="field-view-mode"
              aria-pressed={mode === id}
              data-testid={`field-view-mode-${id}`}
              onClick={() => {
                if (mode !== id) onMode(id);
              }}
            >
              {t(`antennaAlignment.fieldView.${id}`)}
            </button>
          ))}
        </div>
        {/* The body scrolls when the screen is short: a scrolling region takes the focus, so the keyboard can scroll it. */}
        <div className="field-view-body" tabIndex={0}>
          {children}
        </div>
        {dock !== undefined && <div className="field-view-dock">{dock}</div>}
        <p className="field-view-wake" data-testid="field-view-wake">
          {t(`antennaAlignment.field.wake.${lock}`)}
        </p>
      </div>
      {sheet}
    </div>
  );
}
