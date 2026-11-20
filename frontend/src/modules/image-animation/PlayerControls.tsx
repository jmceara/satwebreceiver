// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight, Columns2, Download, Pause, Play, SkipBack, SkipForward } from 'lucide-react';
import { useId } from 'react';

import { Can } from '../../app/permissions';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { DWELL_CHOICES } from './playback';
import { MAX_FPS, MIN_FPS, PLAYBACK_MODES, type PlaybackMode } from './series';

const SPEEDS: readonly number[] = Array.from({ length: MAX_FPS - MIN_FPS + 1 }, (_, n) => MIN_FPS + n);

interface PlayerControlsProps {
  readonly playing: boolean;
  /** The frame shown, from 0, and the number of frames. */
  readonly index: number;
  readonly count: number;
  readonly fps: number;
  readonly mode: PlaybackMode;
  readonly dwellMs: number;
  readonly skipIncomplete: boolean;
  readonly onToggle: () => void;
  readonly onStep: (delta: 1 | -1) => void;
  readonly onSeek: (index: number) => void;
  readonly onFps: (fps: number) => void;
  readonly onMode: (mode: PlaybackMode) => void;
  readonly onDwell: (dwellMs: number) => void;
  readonly onSkipIncomplete: (skip: boolean) => void;
  /** Opens the export of the animation shown. */
  readonly onExport: () => void;
  /** Opens the comparison of the line shown with other lines of the satellite (task 250). */
  readonly onCompare: () => void;
}

/**
 * The controls of the playback: play or pause, first, previous, next and last frame, speed (1 to 20
 * frames per second), loop or back-and-forth mode, the dwell on the last frame and whether frames
 * received incompletely are left out. The same actions are on the keyboard (`Space`, the arrow keys,
 * `Home`, `End`, `+` and `-`). Beside them are the button that opens the export of the animation as a file
 * and the one that opens its comparison with other product lines or a contact sheet.
 */
export function PlayerControls(props: PlayerControlsProps) {
  const { t, formatNumber } = useI18n();
  const id = useId();
  const { playing, index, count, fps, mode, dwellMs, skipIncomplete } = props;
  const single = count < 2;
  return (
    <div className="animation-controls">
      <div className="animation-main">
        <div className="animation-buttons" role="group" aria-label={t('imageAnimation.playback')}>
          <IconButton
            label={t('imageAnimation.first')}
            aria-keyshortcuts="Home"
            disabled={single || index === 0}
            onClick={() => {
              props.onSeek(0);
            }}
          >
            <Icon icon={SkipBack} />
          </IconButton>
          <IconButton
            label={t('imageAnimation.previous')}
            aria-keyshortcuts="ArrowLeft"
            disabled={single || index === 0}
            onClick={() => {
              props.onStep(-1);
            }}
          >
            <Icon icon={ChevronLeft} />
          </IconButton>
          <IconButton
            className="animation-play"
            label={playing ? t('imageAnimation.pause') : t('imageAnimation.play')}
            aria-keyshortcuts="Space"
            aria-pressed={playing}
            disabled={single}
            onClick={props.onToggle}
          >
            <Icon icon={playing ? Pause : Play} />
          </IconButton>
          <IconButton
            label={t('imageAnimation.next')}
            aria-keyshortcuts="ArrowRight"
            disabled={single || index >= count - 1}
            onClick={() => {
              props.onStep(1);
            }}
          >
            <Icon icon={ChevronRight} />
          </IconButton>
          <IconButton
            label={t('imageAnimation.last')}
            aria-keyshortcuts="End"
            disabled={single || index >= count - 1}
            onClick={() => {
              props.onSeek(count - 1);
            }}
          >
            <Icon icon={SkipForward} />
          </IconButton>
        </div>
        <Can permission="images.export">
        <div className="animation-buttons" role="group" aria-label={t('imageAnimation.export.group')}>
          <IconButton label={t('imageAnimation.export.open')} aria-haspopup="dialog" onClick={props.onExport}>
            <Icon icon={Download} />
          </IconButton>
          <IconButton label={t('imageAnimation.compare.open')} aria-haspopup="dialog" onClick={props.onCompare}>
            <Icon icon={Columns2} />
          </IconButton>
        </div>
        </Can>
      </div>
      <div className="animation-options">
        <div className="animation-option">
          <label htmlFor={`${id}-speed`}>{t('imageAnimation.speed')}</label>
          <Select
            id={`${id}-speed`}
            value={fps}
            onChange={(event) => {
              props.onFps(Number(event.target.value));
            }}
          >
            {SPEEDS.map((speed) => (
              <option key={speed} value={speed}>
                {t('imageAnimation.fps', { count: speed })}
              </option>
            ))}
          </Select>
        </div>
        <div className="animation-option">
          <label htmlFor={`${id}-mode`}>{t('imageAnimation.mode')}</label>
          <Select
            id={`${id}-mode`}
            value={mode}
            onChange={(event) => {
              const next = PLAYBACK_MODES.find((candidate) => candidate === event.target.value);
              if (next !== undefined) props.onMode(next);
            }}
          >
            {PLAYBACK_MODES.map((candidate) => (
              <option key={candidate} value={candidate}>
                {t(`imageAnimation.modes.${candidate}`)}
              </option>
            ))}
          </Select>
        </div>
        <div className="animation-option">
          <label htmlFor={`${id}-dwell`}>{t('imageAnimation.dwell')}</label>
          <Select
            id={`${id}-dwell`}
            value={dwellMs}
            onChange={(event) => {
              props.onDwell(Number(event.target.value));
            }}
          >
            {DWELL_CHOICES.map((choice) => (
              <option key={choice} value={choice}>
                {t('imageAnimation.seconds', { value: formatNumber(choice / 1000) })}
              </option>
            ))}
          </Select>
        </div>
        <Switch
          label={t('imageAnimation.skipIncomplete')}
          checked={skipIncomplete}
          onChange={(event) => {
            props.onSkipIncomplete(event.target.checked);
          }}
        />
      </div>
      <p className="animation-keys">{t('imageAnimation.shortcuts')}</p>
    </div>
  );
}
