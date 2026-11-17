// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';

import type { SeriesFrame, SeriesGap } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import type { FrameState } from './framePreloader';
import { isIncompleteStatus } from './playback';
import { gapBoundaries } from './series';

interface TimelineProps {
  readonly frames: readonly SeriesFrame[];
  readonly gaps: readonly SeriesGap[];
  readonly index: number;
  readonly stateOf: (id: string) => FrameState;
  readonly onSeek: (index: number) => void;
}

/**
 * The timeline: a slider over the frames (dragging it shows the frame under it) and, under it, one
 * mark per frame. A frame that is not loaded yet is drawn lighter, one that could not be loaded
 * crossed out, one received incompletely in the attention color; a gap is a vertical mark between
 * the frames it lies between. The gaps are also listed as text, with the number of frames missing.
 */
export function Timeline({ frames, gaps, index, stateOf, onSeek }: TimelineProps) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const id = useId();
  const count = frames.length;
  const boundaries = gapBoundaries(frames, gaps);
  const current = frames[index];
  return (
    <div className="animation-timeline">
      <div className="animation-bar" aria-hidden="true">
        {frames.map((frame, position) => (
          <span
            key={frame.id}
            className="animation-tick"
            data-state={stateOf(frame.id)}
            data-incomplete={isIncompleteStatus(frame.status)}
            data-current={position === index}
          />
        ))}
        {boundaries.map((boundary, position) => (
          <span
            // A gap has no identity of its own: its place in the list is unique.
            key={`${gaps[position]?.from ?? ''}-${String(boundary)}`}
            className="animation-gap"
            style={{ left: `${String((boundary / Math.max(1, count)) * 100)}%` }}
          />
        ))}
      </div>
      <label className="visually-hidden" htmlFor={`${id}-slider`}>
        {t('imageAnimation.timeline')}
      </label>
      <input
        id={`${id}-slider`}
        className="animation-slider"
        type="range"
        min={0}
        max={Math.max(0, count - 1)}
        step={1}
        value={index}
        disabled={count < 2}
        aria-valuetext={
          current === undefined
            ? undefined
            : t('imageAnimation.frameLabel', {
                position: formatNumber(index + 1),
                total: formatNumber(count),
                time: formatDateTime(new Date(current.time), 'utc'),
              })
        }
        onChange={(event) => {
          onSeek(Number(event.target.value));
        }}
      />
      <ul className="animation-legend" aria-label={t('imageAnimation.legend')}>
        <li data-kind="pending">{t('imageAnimation.legendPending')}</li>
        <li data-kind="missing">{t('imageAnimation.legendMissing')}</li>
        <li data-kind="incomplete">{t('imageAnimation.legendIncomplete')}</li>
        <li data-kind="gap">{t('imageAnimation.legendGap')}</li>
      </ul>
      {gaps.length > 0 && (
        <div className="animation-gap-list">
          <h3>{t('imageAnimation.gapsTitle')}</h3>
          <ul>
            {gaps.map((gap) => (
              <li key={`${gap.from}-${gap.to}`}>
                {t('imageAnimation.gap', {
                  count: gap.missingFrames,
                  from: formatDateTime(new Date(gap.from), 'utc'),
                  to: formatDateTime(new Date(gap.to), 'utc'),
                })}
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
