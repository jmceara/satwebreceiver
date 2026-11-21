// SPDX-License-Identifier: GPL-3.0-or-later

import type { FrequencyWindow } from './spectrumPlot';
import { NO_ZOOM, zoomWindow, type FrequencyZoom } from './waterfallPlot';

/**
 * The frequency view shared by the spectrum and the waterfall: the zoom, and a pan used while the operator drags the
 * plot to retune (the plots move with the pointer before the receiver answers). It is a mutable object read by the
 * drawing loops at the display rate, so a drag does not render the page at each pointer move; `version` changes with
 * every change.
 */
export class PlotView {
  private zoomValue: FrequencyZoom = NO_ZOOM;
  private panValue = 0;
  private versionValue = 0;

  get zoom(): FrequencyZoom {
    return this.zoomValue;
  }
  /** Hertz the view is moved by: negative shows lower frequencies. */
  get panHz(): number {
    return this.panValue;
  }
  get version(): number {
    return this.versionValue;
  }

  setZoom(zoom: FrequencyZoom): void {
    if (zoom.factor === this.zoomValue.factor && zoom.position === this.zoomValue.position) return;
    this.zoomValue = { factor: Math.max(1, zoom.factor), position: Math.min(1, Math.max(0, zoom.position)) };
    this.versionValue += 1;
  }

  setPan(hertz: number): void {
    if (hertz === this.panValue) return;
    this.panValue = hertz;
    this.versionValue += 1;
  }
}

/** The window the plots show: the receiver window moved by the pan, then zoomed. */
export function viewWindow(full: FrequencyWindow | null, view: Pick<PlotView, 'zoom' | 'panHz'>): FrequencyWindow | null {
  if (full === null) return null;
  const moved = { startHz: full.startHz + view.panHz, endHz: full.endHz + view.panHz };
  return zoomWindow(moved, view.zoom);
}
