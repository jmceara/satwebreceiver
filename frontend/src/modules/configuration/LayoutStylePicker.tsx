// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { useI18n } from '../../i18n/useI18n';
import { LAYOUT_STYLE_CHOICES, useLayoutStyle, type LayoutStyleChoice } from '../../shared/layoutStyle';

/** A small drawing of each style, in design tokens only: surfaces are outlines, the chosen item is filled. */
function Drawing({ choice }: { readonly choice: LayoutStyleChoice }) {
  const frame = <rect x="0.5" y="0.5" width="47" height="31" rx="3" className="layout-drawing-frame" />;
  let body: ReactNode;
  switch (choice) {
    case 'list-detail':
      body = (
        <>
          <line x1="18" y1="1" x2="18" y2="31" className="layout-drawing-line" />
          <rect x="4" y="6" width="10" height="4" className="layout-drawing-mark" />
          <rect x="4" y="14" width="10" height="3" className="layout-drawing-line-fill" />
          <rect x="4" y="21" width="10" height="3" className="layout-drawing-line-fill" />
          <rect x="22" y="6" width="22" height="3" className="layout-drawing-line-fill" />
          <rect x="22" y="13" width="22" height="3" className="layout-drawing-line-fill" />
        </>
      );
      break;
    case 'table-panel':
      body = (
        <>
          <line x1="30" y1="1" x2="30" y2="31" className="layout-drawing-line" />
          <rect x="4" y="6" width="22" height="4" className="layout-drawing-mark" />
          <rect x="4" y="14" width="22" height="3" className="layout-drawing-line-fill" />
          <rect x="4" y="21" width="22" height="3" className="layout-drawing-line-fill" />
          <rect x="34" y="6" width="10" height="3" className="layout-drawing-line-fill" />
          <rect x="34" y="13" width="10" height="3" className="layout-drawing-line-fill" />
        </>
      );
      break;
    case 'item-page':
      body = (
        <>
          <rect x="4" y="5" width="14" height="4" className="layout-drawing-mark" />
          <rect x="4" y="13" width="40" height="3" className="layout-drawing-line-fill" />
          <rect x="4" y="19" width="40" height="3" className="layout-drawing-line-fill" />
          <rect x="4" y="25" width="26" height="3" className="layout-drawing-line-fill" />
        </>
      );
      break;
    case 'levels':
      body = (
        <>
          <rect x="4" y="5" width="40" height="5" className="layout-drawing-line-fill" />
          <rect x="8" y="13" width="36" height="5" className="layout-drawing-line-fill" />
          <rect x="12" y="21" width="32" height="5" className="layout-drawing-mark" />
        </>
      );
      break;
    case 'auto':
      body = (
        <>
          <line x1="24" y1="1" x2="24" y2="31" className="layout-drawing-line layout-drawing-dashed" />
          <rect x="4" y="6" width="16" height="4" className="layout-drawing-mark" />
          <rect x="4" y="14" width="16" height="3" className="layout-drawing-line-fill" />
          <rect x="28" y="6" width="16" height="3" className="layout-drawing-line-fill" />
          <rect x="28" y="13" width="16" height="3" className="layout-drawing-line-fill" />
        </>
      );
      break;
  }
  return (
    <svg className="layout-drawing" viewBox="0 0 48 32" width="48" height="32" aria-hidden="true" focusable="false">
      {frame}
      {body}
    </svg>
  );
}

/**
 * The option "Layout of list screens" (ADR-038, Configuration → General): five choices as a radio
 * group of real buttons, saved at once in this browser, and the line saying which style applies now.
 */
export function LayoutStylePicker() {
  const { t } = useI18n();
  const { choice, setChoice, style } = useLayoutStyle();
  const styleName = t(`layoutStyle.choice.${style}`);
  return (
    <div className="layout-style">
      <p className="layout-style-title" id="layout-style-title">
        {t('layoutStyle.title')}
      </p>
      <p className="field-help">{t('layoutStyle.help')}</p>
      <div className="layout-style-choices" role="radiogroup" aria-labelledby="layout-style-title">
        {LAYOUT_STYLE_CHOICES.map((option) => (
          <button
            key={option}
            type="button"
            role="radio"
            aria-checked={choice === option}
            className="layout-style-choice"
            onClick={() => {
              setChoice(option);
            }}
          >
            <Drawing choice={option} />
            <span className="layout-style-text">
              <span className="layout-style-name">{t(`layoutStyle.choice.${option}`)}</span>
              <span className="field-help">{t(`layoutStyle.description.${option}`)}</span>
            </span>
          </button>
        ))}
      </div>
      <p className="field-help layout-style-now" aria-live="polite">
        {t(choice === 'auto' ? 'layoutStyle.inUseAutomatic' : 'layoutStyle.inUse', { style: styleName })}
      </p>
    </div>
  );
}
