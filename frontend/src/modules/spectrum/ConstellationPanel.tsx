// SPDX-License-Identifier: GPL-3.0-or-later

import { Crosshair } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';

import type { SocketClient } from '../../api/socket';
import { Badge } from '../../components/Badge';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { MeasurementValue } from '../../components/MeasurementValue';
import { useI18n } from '../../i18n/useI18n';
import { usePageVisible } from './useSpectrumStream';

/** Name of the channel of the demodulated symbols of the running pipeline (task 228). */
export const CONSTELLATION_CHANNEL = 'pipelines.constellation';

/** Normalized coordinate sent as ±127. */
const FULL_SCALE = 2;
/** Share of the previous drawing that fades at each frame. */
const FADE = 0.3;
/** Drawing size of the square canvas, in canvas pixels. */
const SIZE = 320;

/** The data of a `pipelines.constellation` message as sent. */
export interface ConstellationData {
  readonly instance: string | null;
  readonly time: string | null;
  readonly locked: boolean | null;
  readonly merDb: number | null;
  readonly count: number;
  /** Interleaved `i`, `q` as `i8`, Base64. */
  readonly points: string;
}

/** A frame ready to draw. */
export interface ConstellationFrame {
  readonly instance: string;
  readonly locked: boolean | null;
  readonly merDb: number | null;
  /** Interleaved `i`, `q`, normalized: ideal points at ±1 on the real axis. */
  readonly points: Float32Array;
}

function isNullable<T>(value: unknown, check: (v: unknown) => v is T): value is T | null {
  return value === null || check(value);
}

const isString = (v: unknown): v is string => typeof v === 'string';
const isBoolean = (v: unknown): v is boolean => typeof v === 'boolean';
const isFiniteNumber = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

/** Whether a message has the shape of the channel's data. */
export function isConstellationData(value: unknown): value is ConstellationData {
  if (typeof value !== 'object' || value === null) return false;
  const v = value as Record<string, unknown>;
  return (
    isNullable(v['instance'], isString) &&
    isNullable(v['time'], isString) &&
    isNullable(v['locked'], isBoolean) &&
    isNullable(v['merDb'], isFiniteNumber) &&
    isFiniteNumber(v['count']) &&
    isString(v['points'])
  );
}

/** The frame of a message; null when no pipeline runs or the points cannot be read. */
export function decodeConstellation(data: ConstellationData): ConstellationFrame | null {
  if (data.instance === null) return null;
  let bytes: string;
  try {
    bytes = atob(data.points);
  } catch {
    return null;
  }
  const n = Math.min(Math.floor(bytes.length / 2), data.count);
  const points = new Float32Array(n * 2);
  for (let k = 0; k < n * 2; k += 1) {
    const byte = bytes.charCodeAt(k);
    points[k] = ((byte > 127 ? byte - 256 : byte) * FULL_SCALE) / 127;
  }
  return { instance: data.instance, locked: data.locked, merDb: data.merDb, points };
}

/** Colors of the plot, from the `--constellation-*` tokens of the active theme. */
function colors(element: Element) {
  const style = getComputedStyle(element);
  const read = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  return {
    background: read('--spectrum-background', '#000'),
    axis: read('--spectrum-axis', 'gray'),
    ideal: read('--spectrum-marker', 'orange'),
    point: read('--spectrum-trace', 'deepskyblue'),
  };
}

/** Draws `frame` over the previous drawing faded by 30 %, with the axes and the ideal points. */
export function drawConstellation(canvas: HTMLCanvasElement, frame: ConstellationFrame): void {
  const context = canvas.getContext('2d');
  if (context === null) return;
  const c = colors(canvas);
  const toPixel = (v: number) => ((v + FULL_SCALE) / (2 * FULL_SCALE)) * SIZE;
  // Persistence: the previous points fade, the new ones are drawn in full.
  context.globalAlpha = FADE;
  context.fillStyle = c.background;
  context.fillRect(0, 0, SIZE, SIZE);
  context.globalAlpha = 1;
  context.strokeStyle = c.axis;
  context.lineWidth = 1;
  context.beginPath();
  context.moveTo(toPixel(-FULL_SCALE), toPixel(0));
  context.lineTo(toPixel(FULL_SCALE), toPixel(0));
  context.moveTo(toPixel(0), toPixel(-FULL_SCALE));
  context.lineTo(toPixel(0), toPixel(FULL_SCALE));
  // Ticks at ±1.
  for (const at of [-1, 1]) {
    context.moveTo(toPixel(at), toPixel(0) - 4);
    context.lineTo(toPixel(at), toPixel(0) + 4);
    context.moveTo(toPixel(0) - 4, toPixel(at));
    context.lineTo(toPixel(0) + 4, toPixel(at));
  }
  context.stroke();
  context.fillStyle = c.point;
  for (let k = 0; k + 1 < frame.points.length; k += 2) {
    // The quadrature axis points up.
    context.fillRect(toPixel(frame.points[k] ?? 0) - 1, toPixel(-(frame.points[k + 1] ?? 0)) - 1, 2, 2);
  }
  // The ideal points of BPSK, ±1 on the real axis.
  context.strokeStyle = c.ideal;
  context.lineWidth = 2;
  for (const at of [-1, 1]) {
    context.beginPath();
    context.arc(toPixel(at), toPixel(0), 6, 0, 2 * Math.PI);
    context.stroke();
  }
}

interface ConstellationPanelProps {
  readonly services: { readonly socket: Pick<SocketClient, 'subscribe'> };
}

/**
 * The constellation of the running pipeline: the demodulated symbols before quantization, a few
 * frames per second from the `pipelines.constellation` channel, with the modulation error ratio
 * and the lock state. Nothing is drawn while no pipeline runs; a hidden tab unsubscribes.
 */
export function ConstellationPanel({ services }: ConstellationPanelProps) {
  const { t } = useI18n();
  const visible = usePageVisible();
  const [frame, setFrame] = useState<ConstellationFrame | null>(null);
  const canvas = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    if (!visible) return undefined;
    return services.socket.subscribe(CONSTELLATION_CHANNEL, isConstellationData, {
      onEvent: (event) => {
        setFrame(decodeConstellation(event.data));
      },
      onStale: () => {
        setFrame(null);
      },
    });
  }, [services.socket, visible]);

  useEffect(() => {
    if (frame !== null && canvas.current !== null) drawConstellation(canvas.current, frame);
  }, [frame]);

  const lock =
    frame?.locked === true ? (
      <Badge tone="success">{t('constellation.locked')}</Badge>
    ) : frame?.locked === false ? (
      <Badge tone="attention">{t('constellation.unlocked')}</Badge>
    ) : null;

  return (
    <Card>
      <CardHeader title={t('constellation.title')} actions={lock} />
      <CardBody>
        {frame === null ? (
          <EmptyState icon={Crosshair} title={t('constellation.emptyTitle')}>
            {visible ? t('constellation.emptyText') : t('constellation.paused')}
          </EmptyState>
        ) : (
          <div className="constellation">
            <canvas
              ref={canvas}
              className="constellation-canvas"
              width={SIZE}
              height={SIZE}
              role="img"
              aria-label={t('constellation.plotLabel', { instance: frame.instance, count: frame.points.length / 2 })}
            />
            <dl className="spectrum-readout">
              <div>
                <dt>{t('constellation.mer')}</dt>
                <dd>
                  <MeasurementValue
                    measurement={{
                      unit: 'dB',
                      value: frame.merDb === null ? null : Math.round(frame.merDb * 10) / 10,
                      provenance: frame.merDb === null ? 'unavailable' : 'calculated',
                    }}
                  />
                </dd>
              </div>
              <div>
                <dt>{t('constellation.instance')}</dt>
                <dd>{frame.instance}</dd>
              </div>
            </dl>
            <p className="spectrum-note">{t('constellation.help')}</p>
          </div>
        )}
      </CardBody>
    </Card>
  );
}
