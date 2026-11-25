// SPDX-License-Identifier: GPL-3.0-or-later

import { Eye, EyeOff } from 'lucide-react';
import { useId } from 'react';

import type { CoverageRegion } from '../api/types';
import { useI18n } from '../i18n/useI18n';
import { Button } from './Button';
import { Icon } from './Icon';

/** The size of one hatch step on the screen, in pixels: it stays the same at every zoom. */
const HATCH_STEP_PX = 12;
const HATCH_LINE_PX = 2;

export interface MissingAreasOverlayProps {
  /** Where the image holds no received data, in the pixels of the image. */
  readonly regions: readonly CoverageRegion[];
  /** The size of the image the regions refer to. */
  readonly width: number;
  readonly height: number;
  /** The zoom of the view (screen pixels per image pixel): the hatch is drawn at a constant size on the screen. */
  readonly scale: number;
  /** Whether the hatched pattern is drawn; off, the areas are plain and stay visibly empty. */
  readonly pattern: boolean;
}

/**
 * The areas of an image that were not received (task 094), drawn over the picture in the layer of the
 * viewer so they follow zoom and pan. An area is opaque: nothing of the file underneath (the fill the
 * receiver wrote where data is missing) shows through. The pattern is hatched with the tokens
 * `--missing-fill` and `--missing-line`; without it the area is the plain fill. The drawing is
 * decoration: the state is said in text by {@link MissingAreasLegend} and the completeness badge.
 */
export function MissingAreasOverlay({ regions, width, height, scale, pattern }: MissingAreasOverlayProps) {
  const patternId = useId();
  const safeScale = scale > 0 ? scale : 1;
  const step = HATCH_STEP_PX / safeScale;
  return (
    <svg
      className="missing-areas"
      viewBox={`0 0 ${String(width)} ${String(height)}`}
      preserveAspectRatio="none"
      aria-hidden="true"
      focusable="false"
      data-pattern={pattern ? 'on' : 'off'}
    >
      {pattern && (
        <defs>
          <pattern id={patternId} patternUnits="userSpaceOnUse" width={step} height={step} patternTransform="rotate(45)">
            <rect width={step} height={step} className="missing-areas-fill" />
            <line x1={0} y1={0} x2={0} y2={step} className="missing-areas-line" strokeWidth={HATCH_LINE_PX / safeScale} />
          </pattern>
        </defs>
      )}
      {regions.map((region) => (
        <rect
          key={`${String(region.x)}:${String(region.y)}:${String(region.width)}:${String(region.height)}`}
          className={pattern ? undefined : 'missing-areas-fill'}
          x={region.x}
          y={region.y}
          width={region.width}
          height={region.height}
          fill={pattern ? `url(#${patternId})` : undefined}
          data-kind={region.kind}
        />
      ))}
    </svg>
  );
}

export interface MissingAreasLegendProps {
  readonly regions: readonly CoverageRegion[];
  /** Whether every missing area is in `regions`. */
  readonly complete: boolean;
  readonly pattern: boolean;
  readonly onTogglePattern: () => void;
}

/**
 * The lines the regions touch, each counted once: two areas of one partial line block (task 302,
 * Meteor LRPT) share their lines.
 */
function linesTouched(regions: readonly CoverageRegion[]): number {
  const spans = regions.map((r) => [r.y, r.y + r.height] as const).sort((a, b) => a[0] - b[0]);
  let lines = 0;
  let end = -1;
  for (const [from, to] of spans) {
    const start = Math.max(from, end);
    if (to > start) {
      lines += to - start;
    }
    end = Math.max(end, to);
  }
  return lines;
}

/**
 * The legend of the missing areas: a swatch with the pattern, "Not received", how many areas and
 * the lines they touch (counted from the list, nothing estimated) and the button that hides the
 * pattern. The text is what says the state; the pattern is only a help.
 */
export function MissingAreasLegend({ regions, complete, pattern, onTogglePattern }: MissingAreasLegendProps) {
  const { t } = useI18n();
  const lines = linesTouched(regions);
  return (
    <div className="missing-legend" role="group" aria-label={t('viewer.missing.group')}>
      <span className="missing-swatch" data-pattern={pattern ? 'on' : 'off'} aria-hidden="true" />
      <span className="missing-legend-text">
        <strong>{t('viewer.missing.legend')}</strong>{' '}
        {t('viewer.missing.summary', {
          regions: t('viewer.missing.regions', { count: regions.length }),
          lines: t('viewer.missing.lines', { count: lines }),
        })}
      </span>
      {!complete && (
        <span className="missing-legend-note" role="note">
          {t('viewer.missing.notListed')}
        </span>
      )}
      <Button
        variant="secondary"
        size="small"
        title={pattern ? t('viewer.missing.hideHint') : t('viewer.missing.showHint')}
        onClick={onTogglePattern}
      >
        <Icon icon={pattern ? EyeOff : Eye} />
        {pattern ? t('viewer.missing.hide') : t('viewer.missing.show')}
      </Button>
    </div>
  );
}
