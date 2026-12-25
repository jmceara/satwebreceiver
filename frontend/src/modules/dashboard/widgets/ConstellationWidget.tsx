// SPDX-License-Identifier: GPL-3.0-or-later

import { Crosshair } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';

import { EmptyState } from '../../../components/EmptyState';
import { useI18n } from '../../../i18n/useI18n';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { usePageActions } from '../../../shared/widgets/pageActions';
import type { WidgetProps } from '../../../shared/widgets/types';
import { StandardState } from '../../../shared/widgets/WidgetBody';
import { CONSTELLATION_CHANNEL, decodeConstellation, drawConstellation, isConstellationData, type ConstellationFrame } from '../../spectrum/ConstellationPanel';
import { usePageVisible } from '../../spectrum/useSpectrumStream';
import { usePageData } from '../data/PageData';
import { useWidgetServices } from './services';

const HEIGHT = 270;

/** Whether the element is on the screen; `true` where the browser cannot tell. */
function useOnScreen(element: HTMLElement | null): boolean {
  const [seen, setSeen] = useState(typeof IntersectionObserver === 'undefined');
  useEffect(() => {
    if (element === null || typeof IntersectionObserver === 'undefined') return undefined;
    const observer = new IntersectionObserver((entries) => {
      setSeen(entries.at(-1)?.isIntersecting === true);
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [element]);
  return seen;
}

function Points({ editing }: { readonly editing: boolean }) {
  const { t, formatNumber } = useI18n();
  const { content } = useWidgetServices();
  const { paused } = usePageData();
  const [box, setBox] = useState<HTMLDivElement | null>(null);
  const pageVisible = usePageVisible();
  const onScreen = useOnScreen(box);
  const following = pageVisible && onScreen && !paused && !editing;
  const [answer, setAnswer] = useState<{ readonly frame: ConstellationFrame | null } | null>(null);
  const [width, setWidth] = useState(HEIGHT);
  const canvas = useRef<HTMLCanvasElement>(null);
  const { socket } = content;

  // The points cost the station and the network: they are asked for only while somebody can see them.
  useEffect(() => {
    if (!following) return undefined;
    return socket.subscribe(CONSTELLATION_CHANNEL, isConstellationData, {
      onEvent: (event) => {
        setAnswer({ frame: decodeConstellation(event.data) });
      },
      onStale: () => {
        setAnswer({ frame: null });
      },
    });
  }, [socket, following]);
  useEffect(() => {
    if (box === null || typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(() => {
      if (box.clientWidth > 0) setWidth(box.clientWidth);
    });
    observer.observe(box);
    return () => {
      observer.disconnect();
    };
  }, [box]);
  const frame = answer?.frame ?? null;
  useEffect(() => {
    if (frame !== null && canvas.current !== null) drawConstellation(canvas.current, frame);
  }, [frame, width]);

  return (
    <div ref={setBox} className="constellation-widget">
      {frame === null ? (
        <EmptyState icon={Crosshair} title={t(answer === null ? 'constellation.waiting' : 'constellation.emptyTitle')}>
          {answer === null ? '' : t('constellation.widgetEmpty')}
        </EmptyState>
      ) : (
        <>
          <canvas ref={canvas} width={width} height={HEIGHT} role="img" aria-label={t('constellation.plotLabel', { instance: frame.instance, count: frame.points.length / 2 })} />
          <p className="chain-read">
            <span>{t(frame.locked === false ? 'constellation.readUnlocked' : 'constellation.read', { modulation: frame.modulation.toUpperCase() })}</span>
            <span>
              {t('chain.gauge.mer')} <b>{frame.merDb === null ? '—' : `${formatNumber(frame.merDb, { minimumFractionDigits: 2, maximumFractionDigits: 2 })} dB`}</b>
            </span>
          </p>
        </>
      )}
    </div>
  );
}

/**
 * The demodulated symbols of the reception (task 414): the points, followed only while they are on the screen. The station does not
 * publish an eye diagram, and the widget says so.
 */
export default function ConstellationWidget({ id, options, editing }: WidgetProps) {
  const { t } = useI18n();
  const actions = usePageActions();
  const [view, setView] = useState(options['view'] === 'eye' ? 'eye' : 'points');
  return (
    <>
      <WidgetHead place="extras">
        <div className="chain-segment" role="group" aria-label={t('constellation.view')}>
          {(['points', 'eye'] as const).map((value) => (
            <button
              key={value}
              type="button"
              aria-pressed={view === value}
              onClick={() => {
                setView(value);
                actions?.saveOptions(id, { view: value });
              }}
            >
              {t(value === 'points' ? 'constellation.points' : 'constellation.eye')}
            </button>
          ))}
        </div>
      </WidgetHead>
      {view === 'eye' ? <StandardState state="unsupported" /> : <Points editing={editing} />}
    </>
  );
}
