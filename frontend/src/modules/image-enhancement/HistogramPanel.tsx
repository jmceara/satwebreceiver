// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ChainStep, Histogram } from '../../api/enhancement';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { useHistogram, type AskHistogram, type HistogramState } from './useHistogram';

const WIDTH = 256;
const HEIGHT = 80;

/** Height of a bar, 0 to the height of the chart: linear, or logarithmic so a few tall bins do not hide the rest. */
export function barHeights(bins: readonly number[], logarithmic: boolean): number[] {
  const scale = (n: number) => (logarithmic ? Math.log1p(n) : n);
  const tallest = Math.max(0, ...bins.map(scale));
  if (tallest === 0) return bins.map(() => 0);
  return bins.map((n) => (n === 0 ? 0 : Math.max(1, Math.round((scale(n) / tallest) * HEIGHT))));
}

interface ChartProps {
  readonly histogram: Histogram;
  readonly logarithmic: boolean;
  readonly label: string;
}

function Chart({ histogram, logarithmic, label }: ChartProps) {
  const heights = barHeights(histogram.bins, logarithmic);
  const step = WIDTH / histogram.bins.length;
  return (
    <svg className="histogram-chart" viewBox={`0 0 ${String(WIDTH)} ${String(HEIGHT)}`} preserveAspectRatio="none" role="img" aria-label={label}>
      {heights.map((height, index) =>
        height === 0 ? null : <rect key={index} x={index * step} y={HEIGHT - height} width={step} height={height} className="histogram-bar" />,
      )}
    </svg>
  );
}

interface HistogramPanelProps {
  readonly productId: string;
  readonly chain: readonly ChainStep[];
  readonly maxSide: number;
  readonly enabled: boolean;
  readonly ask?: AskHistogram | undefined;
  readonly debounceMs?: number | undefined;
}

/**
 * The histogram of the original and, when the chain has a step, of its result (task 099), at the bit depth the image was
 * transmitted with and made on the reduced picture the preview shows. Samples of lines that were never received are
 * not counted and the panel says how many were left out. The scale is linear or logarithmic.
 */
export function HistogramPanel({ productId, chain, maxSide, enabled, ask, debounceMs }: HistogramPanelProps) {
  const { t, formatNumber } = useI18n();
  const [logarithmic, setLogarithmic] = useState(false);
  const original = useHistogram({ productId, chain: [], maxSide, enabled: true, ask, debounceMs });
  const result = useHistogram({
    productId,
    chain,
    maxSide,
    enabled: enabled && chain.length > 0,
    ask: chain.length > 0 ? ask : undefined,
    debounceMs,
  });
  // A service that cannot make a histogram shows no panel: nothing is invented.
  if (ask === undefined) return null;

  const section = (name: string, state: HistogramState) => {
    const histogram = state.status === 'idle' ? null : state.histogram;
    return (
      <figure className="histogram-figure" data-state={state.status}>
        <figcaption>{name}</figcaption>
        {histogram !== null ? (
          <>
            <Chart
              histogram={histogram}
              logarithmic={logarithmic}
              label={t('imageEnhancement.histogram.chartLabel', { name, bits: histogram.bitDepth, total: formatNumber(histogram.total) })}
            />
            <div className="histogram-axis" aria-hidden="true">
              <span>0</span>
              <span>{formatNumber(histogram.maxValue)}</span>
            </div>
            <p className="histogram-facts">
              {t('imageEnhancement.histogram.counted', { total: formatNumber(histogram.total), bits: histogram.bitDepth })}
              {histogram.excluded > 0 && ` ${t('imageEnhancement.histogram.excluded', { count: formatNumber(histogram.excluded) })}`}
            </p>
          </>
        ) : state.status === 'unavailable' ? (
          <p className="histogram-facts">{t('imageEnhancement.histogram.unavailable')}</p>
        ) : (
          <LoadingIndicator />
        )}
      </figure>
    );
  };

  return (
    <Card>
      <CardHeader title={t('imageEnhancement.histogram.title')} subtitle={t('imageEnhancement.histogram.subtitle')} />
      <CardBody>
        <Switch
          label={t('imageEnhancement.histogram.logarithmic')}
          checked={logarithmic}
          onChange={(event) => {
            setLogarithmic(event.target.checked);
          }}
        />
        {section(t('imageEnhancement.histogram.original'), original)}
        {chain.length > 0 && section(t('imageEnhancement.histogram.result'), result)}
      </CardBody>
    </Card>
  );
}
