// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useMemo, useReducer } from 'react';

import {
  PAN_STEP,
  ZOOM_STEP,
  actualView,
  clampView,
  fitView,
  isFit,
  maxScale,
  panBy as panView,
  percentOf,
  sameDimensions,
  zoomAt,
  type Point,
  type Size,
  type View,
} from './viewTransform';

interface State {
  readonly area: Size;
  readonly image: Size | null;
  readonly view: View;
  /** The view is "fit": it follows the area and the image until the person zooms or pans. */
  readonly fitted: boolean;
  readonly keepView: boolean;
  readonly smoothing: boolean;
}

type Action =
  | { readonly type: 'area'; readonly area: Size }
  | { readonly type: 'image'; readonly image: Size | null }
  | { readonly type: 'zoom'; readonly factor: number; readonly point: Point }
  | { readonly type: 'pan'; readonly dx: number; readonly dy: number }
  | { readonly type: 'fit' }
  | { readonly type: 'actual' }
  | { readonly type: 'keep'; readonly on: boolean }
  | { readonly type: 'smoothing'; readonly on: boolean };

const NO_AREA: Size = { width: 0, height: 0 };
const NO_IMAGE: Size = { width: 1, height: 1 };
const INITIAL: State = {
  area: NO_AREA,
  image: null,
  view: { scale: 1, x: 0, y: 0 },
  fitted: true,
  keepView: false,
  smoothing: false,
};

function reduce(state: State, action: Action): State {
  const image = state.image ?? NO_IMAGE;
  switch (action.type) {
    case 'area': {
      if (action.area.width === state.area.width && action.area.height === state.area.height) return state;
      const view = state.fitted ? fitView(action.area, image) : clampView(state.view, action.area, image);
      return { ...state, area: action.area, view, fitted: state.fitted };
    }
    case 'image': {
      const keep = state.keepView && !state.fitted && sameDimensions(state.image, action.image);
      const next = action.image ?? NO_IMAGE;
      if (keep) return { ...state, image: action.image, view: clampView(state.view, state.area, next) };
      return { ...state, image: action.image, view: fitView(state.area, next), fitted: true };
    }
    case 'zoom': {
      const view = zoomAt(state.view, action.factor, action.point, state.area, image);
      return { ...state, view, fitted: isFit(view, state.area, image) };
    }
    case 'pan': {
      const view = panView(state.view, action.dx, action.dy, state.area, image);
      return { ...state, view };
    }
    case 'fit':
      return { ...state, view: fitView(state.area, image), fitted: true };
    case 'actual': {
      const view = actualView(state.view, state.area, image);
      return { ...state, view, fitted: isFit(view, state.area, image) };
    }
    case 'keep':
      return { ...state, keepView: action.on };
    case 'smoothing':
      return { ...state, smoothing: action.on };
  }
}

/** What the viewer and its controls use to drive one view. */
export interface ViewController {
  readonly view: View;
  readonly area: Size;
  /** The size of the original image the scale refers to; `null` until it is known. */
  readonly image: Size | null;
  /** The zoom as a whole percentage of the original pixels. */
  readonly percent: number;
  readonly atFit: boolean;
  readonly atMax: boolean;
  readonly keepView: boolean;
  readonly smoothing: boolean;
  readonly setArea: (area: Size) => void;
  readonly setImage: (image: Size | null) => void;
  /** Multiplies the zoom by `factor` about `point` (relative to the centre of the area; the centre by default). */
  readonly zoomBy: (factor: number, point?: Point) => void;
  readonly zoomIn: () => void;
  readonly zoomOut: () => void;
  readonly panBy: (dx: number, dy: number) => void;
  /** One keyboard pan step in `direction`. */
  readonly panStep: (dx: -1 | 0 | 1, dy: -1 | 0 | 1) => void;
  readonly fit: () => void;
  readonly actualSize: () => void;
  readonly setKeepView: (on: boolean) => void;
  readonly setSmoothing: (on: boolean) => void;
}

/**
 * The view transform of one viewer or of several: zoom, pan, fit and 100 % within the limits, the
 * keep-view rule and the smoothing choice. It knows nothing of the picture element, so a comparison
 * (task 172) can hand the same controller to two viewers.
 */
export function useViewTransform(): ViewController {
  const [state, dispatch] = useReducer(reduce, INITIAL);
  const setArea = useCallback((area: Size) => {
    dispatch({ type: 'area', area });
  }, []);
  const setImage = useCallback((image: Size | null) => {
    dispatch({ type: 'image', image });
  }, []);
  const zoomBy = useCallback((factor: number, point: Point = { x: 0, y: 0 }) => {
    dispatch({ type: 'zoom', factor, point });
  }, []);
  const zoomIn = useCallback(() => {
    dispatch({ type: 'zoom', factor: ZOOM_STEP, point: { x: 0, y: 0 } });
  }, []);
  const zoomOut = useCallback(() => {
    dispatch({ type: 'zoom', factor: 1 / ZOOM_STEP, point: { x: 0, y: 0 } });
  }, []);
  const panBy = useCallback((dx: number, dy: number) => {
    dispatch({ type: 'pan', dx, dy });
  }, []);
  const panStep = useCallback((dx: -1 | 0 | 1, dy: -1 | 0 | 1) => {
    // The arrow moves the view, so the image goes the other way.
    dispatch({ type: 'pan', dx: -dx * PAN_STEP, dy: -dy * PAN_STEP });
  }, []);
  const fit = useCallback(() => {
    dispatch({ type: 'fit' });
  }, []);
  const actualSize = useCallback(() => {
    dispatch({ type: 'actual' });
  }, []);
  const setKeepView = useCallback((on: boolean) => {
    dispatch({ type: 'keep', on });
  }, []);
  const setSmoothing = useCallback((on: boolean) => {
    dispatch({ type: 'smoothing', on });
  }, []);

  return useMemo(() => {
    const image = state.image ?? NO_IMAGE;
    return {
      view: state.view,
      area: state.area,
      image: state.image,
      percent: percentOf(state.view),
      atFit: isFit(state.view, state.area, image),
      atMax: state.view.scale >= maxScale(state.area, image) - 1e-9,
      keepView: state.keepView,
      smoothing: state.smoothing,
      setArea,
      setImage,
      zoomBy,
      zoomIn,
      zoomOut,
      panBy,
      panStep,
      fit,
      actualSize,
      setKeepView,
      setSmoothing,
    };
  }, [state, setArea, setImage, zoomBy, zoomIn, zoomOut, panBy, panStep, fit, actualSize, setKeepView, setSmoothing]);
}
