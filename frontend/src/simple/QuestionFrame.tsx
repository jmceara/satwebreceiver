// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, type ReactNode } from 'react';

import { useI18n } from '../i18n/useI18n';
import { SimpleIcon, SimpleLogo } from './icons';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

/** The frame of one question: the way back or the name, the step of the first run, the question and the answer at the bottom. */
export function QuestionFrame({
  step,
  name,
  title,
  lead,
  onBack,
  footer,
  centred = false,
  children,
}: {
  /** The number of the step and how many there are; `null` outside the first run. */
  readonly step: { readonly number: number; readonly total: number } | null;
  /** The words beside the way back; "Back" when absent. */
  readonly name?: string | undefined;
  readonly title: string;
  readonly lead: string | null;
  readonly onBack: (() => void) | null;
  readonly footer: ReactNode;
  /** The title in the middle, over a picture. */
  readonly centred?: boolean;
  readonly children: ReactNode;
}) {
  const { t } = useI18n();
  const heading = useRef<HTMLHeadingElement>(null);
  const number = step?.number;
  // Each question starts at its title, for the keyboard and for a screen reader.
  useEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, [number]);
  return (
    <>
      <header className="sm-hd">
        <div className="sm-brand">
          {onBack === null ? (
            <SimpleLogo />
          ) : (
            <button type="button" className="sm-icon-btn" aria-label={t('simpleApp.setup.back')} onClick={onBack}>
              <SimpleIcon name="back" />
            </button>
          )}
          <span>{name ?? (onBack === null ? PRODUCT_NAME : t('simpleApp.setup.back'))}</span>
        </div>
        {step !== null && <span className="sm-step">{t('simpleApp.setup.step', { step: step.number, total: step.total })}</span>}
      </header>
      {step !== null && (
        <div className="sm-progress" aria-hidden="true">
          {Array.from({ length: step.total }, (_, index) => (
            <i key={index} className={index < step.number ? 'sm-on' : undefined} />
          ))}
        </div>
      )}
      <main id="main-content" className="sm-scroll" tabIndex={-1}>
        <div className="sm-question">
          <div className={centred ? 'sm-centred' : undefined}>
            <h1 ref={heading} tabIndex={-1}>
              {title}
            </h1>
            {lead !== null && <p className="sm-lead">{lead}</p>}
          </div>
          {children}
        </div>
      </main>
      {footer !== null && (
        <footer className="sm-foot">
          <div>{footer}</div>
        </footer>
      )}
    </>
  );
}
