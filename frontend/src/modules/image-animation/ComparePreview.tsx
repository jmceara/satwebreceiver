// SPDX-License-Identifier: GPL-3.0-or-later

import { type CSSProperties, useId, useState } from 'react';

import { previewUrl } from '../../api/products';
import { useI18n } from '../../i18n/useI18n';
import type { LineRef } from './compositionRequest';
import type { CompareKind, PreviewPicture } from './useCompareForm';

interface ComparePreviewProps {
  readonly kind: CompareKind;
  /** The pictures of one scan, the first line's first. */
  readonly pictures: readonly PreviewPicture[];
  /** The columns of the layout, or of the contact sheet. */
  readonly columns: number;
  /** The style of a transition. */
  readonly style: string;
  readonly name: (line: LineRef) => string;
  /** The scan the pictures are of, already formatted. */
  readonly scanTime: string | null;
  readonly toleranceSeconds: number;
  /** The width over the height of the pictures, when the index says; the tiles keep it. */
  readonly ratio: number | null;
}

/**
 * A still preview of what the server will make, drawn from the stored previews of one scan: the panels or
 * the contact sheet as a grid, the transition as two pictures one over the other with a slider that moves
 * the change by hand. It is a preview: the server makes the real picture, and a panel with no frame for the
 * scan is an explicit tile, never another time's picture.
 */
export function ComparePreview({ kind, pictures, columns, style, name, scanTime, toleranceSeconds, ratio }: ComparePreviewProps) {
  const { t } = useI18n();
  const headingId = useId();
  return (
    <section className="compare-preview" aria-labelledby={headingId} data-kind={kind}>
      <h3 id={headingId}>{t('imageAnimation.compare.preview.title')}</h3>
      <p className="compare-note">
        {t('imageAnimation.compare.preview.note')}
        {scanTime !== null && ` ${t('imageAnimation.compare.preview.scan', { time: scanTime })}`}
      </p>
      {kind === 'transition' ? (
        <TransitionPreview pictures={pictures} style={style} name={name} toleranceSeconds={toleranceSeconds} ratio={ratio} />
      ) : (
        <ul className="compare-grid" style={{ '--compare-columns': String(columns) } as CSSProperties}>
          {pictures.map((picture) => (
            <li key={picture.key} className="compare-tile" data-gap={picture.id === null ? 'true' : undefined}>
              <figure>
                <div className="compare-frame" style={ratio === null ? undefined : { aspectRatio: String(ratio) }}>
                  {picture.id === null ? (
                    <p className="compare-gap">{t('imageAnimation.compare.preview.noFrame', { seconds: toleranceSeconds })}</p>
                  ) : (
                    <img src={previewUrl(picture.id)} alt="" loading="lazy" decoding="async" draggable={false} />
                  )}
                </div>
                <figcaption>{picture.label === '' ? name(picture.line) : picture.label}</figcaption>
              </figure>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function TransitionPreview({
  pictures,
  style,
  name,
  toleranceSeconds,
  ratio,
}: Pick<ComparePreviewProps, 'pictures' | 'style' | 'name' | 'toleranceSeconds' | 'ratio'>) {
  const { t, formatNumber } = useI18n();
  const sliderId = useId();
  const [percent, setPercent] = useState(50);
  const [one, two] = pictures;
  if (one === undefined || two === undefined) return null;
  const a = one.label === '' ? name(one.line) : one.label;
  const b = two.label === '' ? name(two.line) : two.label;
  // Cross-fade: the second picture fades in over the first. Wipe: it is uncovered from the left edge.
  const over: CSSProperties = style === 'wipe' ? { clipPath: `inset(0 ${String(100 - percent)}% 0 0)` } : { opacity: percent / 100 };
  return (
    <div className="compare-transition">
      {two.id === null ? (
        <p className="compare-gap compare-gap-box">{t('imageAnimation.compare.preview.noFrame', { seconds: toleranceSeconds })}</p>
      ) : (
        <>
          <div className="compare-stack" style={ratio === null ? undefined : { aspectRatio: String(ratio) }}>
            {one.id !== null && <img src={previewUrl(one.id)} alt={a} loading="lazy" decoding="async" draggable={false} />}
            <img className="compare-over" src={previewUrl(two.id)} alt={b} style={over} loading="lazy" decoding="async" draggable={false} />
          </div>
          <div className="compare-slider">
            <label htmlFor={sliderId}>{t('imageAnimation.compare.preview.change')}</label>
            <input
              id={sliderId}
              type="range"
              min={0}
              max={100}
              step={1}
              value={percent}
              aria-valuetext={t('imageAnimation.compare.preview.changeValue', { percent: formatNumber(percent), a, b })}
              onChange={(event) => {
                setPercent(Number(event.target.value));
              }}
            />
            <span className="compare-slider-value">{t('comparison.percent', { percent: formatNumber(percent) })}</span>
          </div>
        </>
      )}
    </div>
  );
}
