// SPDX-License-Identifier: GPL-3.0-or-later

/** A tone whose pitch follows the signal; `null` pitch is silence. */
export interface TonePlayer {
  readonly setPitch: (hertz: number | null) => void;
  readonly stop: () => void;
}

/** Makes a player, or `null` when the browser has no audio. */
export type TonePlayerFactory = () => TonePlayer | null;

/** The audio constructor of the browser, absent from some environments. */
interface AudioWindow {
  readonly AudioContext?: typeof AudioContext;
  readonly webkitAudioContext?: typeof AudioContext;
}

/** Peak volume of the tone: an alignment aid, never loud. */
const VOLUME = 0.08;
/** Seconds the pitch and the volume take to follow a change, so that a step does not click. */
const GLIDE_S = 0.05;

/**
 * The tone of the browser: a sine oscillator through a gain, started by the operator's own action
 * (the switch), because a browser does not let a page make sound by itself. It is opt-in and off
 * by default; the page stops it when the switch goes off or the page closes.
 */
export const browserTonePlayer: TonePlayerFactory = () => {
  const audio = window as unknown as AudioWindow;
  const Context = audio.AudioContext ?? audio.webkitAudioContext;
  if (Context === undefined) return null;
  let context: AudioContext;
  try {
    context = new Context();
  } catch {
    return null;
  }
  const oscillator = context.createOscillator();
  const gain = context.createGain();
  oscillator.type = 'sine';
  gain.gain.value = 0;
  oscillator.connect(gain);
  gain.connect(context.destination);
  oscillator.start();
  void context.resume();
  return {
    setPitch: (hertz) => {
      const now = context.currentTime;
      if (hertz === null) {
        gain.gain.setTargetAtTime(0, now, GLIDE_S);
      } else {
        oscillator.frequency.setTargetAtTime(hertz, now, GLIDE_S);
        gain.gain.setTargetAtTime(VOLUME, now, GLIDE_S);
      }
    },
    stop: () => {
      oscillator.stop();
      void context.close();
    },
  };
};
