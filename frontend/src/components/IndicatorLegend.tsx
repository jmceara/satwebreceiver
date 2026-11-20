// SPDX-License-Identifier: GPL-3.0-or-later

/** How a legend entry is drawn: the swatch repeats the shape of the mark it names, so colour is never the only key. */
export type LegendKind = 'needle' | 'dashed-needle' | 'band' | 'mask' | 'threshold';

export interface LegendItem {
  readonly kind: LegendKind;
  /** Already translated text of the entry. */
  readonly text: string;
}

function Swatch({ kind }: { readonly kind: LegendKind }) {
  return (
    <svg className="legend-swatch" viewBox="0 0 28 12" aria-hidden="true" focusable="false">
      {kind === 'needle' && <polygon className="needle-true" points="2,6 20,2 26,6 20,10" />}
      {kind === 'dashed-needle' && (
        <>
          <line className="needle-magnetic" x1="2" y1="6" x2="20" y2="6" />
          <polygon className="needle-magnetic-head" points="26,6 19,2 19,10" />
        </>
      )}
      {kind === 'band' && <rect className="indicator-band" x="2" y="2" width="24" height="8" />}
      {kind === 'mask' && <line className="indicator-mask" x1="2" y1="6" x2="26" y2="6" />}
      {kind === 'threshold' && <line className="indicator-threshold" x1="14" y1="1" x2="14" y2="11" />}
    </svg>
  );
}

/** The text key of an indicator: what each needle, band and line means, in words next to a swatch of its shape. */
export function IndicatorLegend({ items, label }: { readonly items: readonly LegendItem[]; readonly label: string }) {
  return (
    <ul className="indicator-legend" aria-label={label}>
      {items.map((item) => (
        <li key={item.kind}>
          <Swatch kind={item.kind} />
          <span>{item.text}</span>
        </li>
      ))}
    </ul>
  );
}
