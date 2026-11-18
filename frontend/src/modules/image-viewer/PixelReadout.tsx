// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import type { ProductCalibration, ProductPixel } from '../../api/types';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { MISSING_VALUE } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { type PointerStore, usePointedPixel } from './pointerStore';
import { isKelvin, toCelsius, unitLabel, valueDigits, valueOfCount } from './pixelValue';

/** What the readout needs from the API. */
export type PixelApi = Pick<ApiClient, 'getProductPixel'>;

/** The wait after the pointer stops before the pixel is asked for, in milliseconds. */
export const POINTER_SETTLE_MS = 120;

type Read =
  | { readonly status: 'idle' }
  | { readonly status: 'ready'; readonly pixel: ProductPixel }
  | { readonly status: 'unavailable' }
  | { readonly status: 'error' };

interface ReadoutProps {
  readonly id: string;
  readonly api: PixelApi;
  readonly calibration: ProductCalibration;
  /** Where the pointer is over the original image; `null` pixel when it is not over it. */
  readonly pointer: PointerStore;
}

/**
 * The physical value under the pointer (task 244): the position, the count of the original pixel
 * and its value in the unit of the product (also in °C for kelvin). The count is the transmitted
 * one, read from the original by the server; the value comes from the calibration table of the
 * product, so nothing is estimated here. A line that was not received is said so instead of being
 * shown as a measurement. Pointer only.
 */
export function PixelReadout({ id, api, calibration, pointer }: ReadoutProps) {
  const { t, formatNumber } = useI18n();
  const point = usePointedPixel(pointer);
  const [read, setRead] = useState<Read>({ status: 'idle' });
  const x = point?.x ?? null;
  const y = point?.y ?? null;
  const { getProductPixel } = api;
  useEffect(() => {
    if (x === null || y === null) return undefined;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      getProductPixel(id, x, y, { signal: controller.signal }).then(
        (pixel) => {
          if (!controller.signal.aborted) setRead({ status: 'ready', pixel });
        },
        (error: unknown) => {
          if (controller.signal.aborted) return;
          setRead({ status: isApiClientError(error) && error.status === 422 ? 'unavailable' : 'error' });
        },
      );
    }, POINTER_SETTLE_MS);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [getProductPixel, id, x, y]);

  const digits = valueDigits(calibration);
  const number = (value: number, fraction: number) =>
    formatNumber(value, { minimumFractionDigits: fraction, maximumFractionDigits: fraction });
  const quantity =
    calibration.quantity === 'other'
      ? calibration.name === ''
        ? t('viewer.pixel.value')
        : calibration.name
      : t(`viewer.pixel.quantity.${calibration.quantity}`);
  const shown = read.status === 'ready' ? read.pixel : null;
  const value = shown === null ? null : valueOfCount(calibration, shown.count);
  const unit = unitLabel(calibration);
  return (
    <Card>
      <CardHeader title={t('viewer.pixel.title')} level={2} />
      <CardBody>
        {read.status === 'unavailable' ? (
          <p className="pixel-note">{t('viewer.pixel.unavailable')}</p>
        ) : read.status === 'error' ? (
          <p className="pixel-note" role="status">
            {t('viewer.pixel.error')}
          </p>
        ) : shown === null ? (
          <p className="pixel-note">{t('viewer.pixel.hint')}</p>
        ) : (
          <dl className="pixel-readout">
            <div className="pixel-row">
              <dt>{t('viewer.pixel.position')}</dt>
              <dd className="pixel-value">{t('viewer.pixel.positionValue', { x: formatNumber(shown.x), y: formatNumber(shown.y) })}</dd>
            </div>
            <div className="pixel-row">
              <dt>{t('viewer.pixel.count')}</dt>
              <dd className="pixel-value">{formatNumber(shown.count)}</dd>
            </div>
            <div className="pixel-row">
              <dt>{quantity}</dt>
              <dd className="pixel-value">
                {!shown.received ? (
                  <span>{t('viewer.pixel.notReceived')}</span>
                ) : value === null ? (
                  <span role="img" aria-label={t('viewer.pixel.noValue')}>
                    {MISSING_VALUE}
                  </span>
                ) : (
                  <span>{unit === '' ? number(value, digits) : `${number(value, digits)} ${unit}`}</span>
                )}
              </dd>
            </div>
            {shown.received && value !== null && isKelvin(calibration) && (
              <div className="pixel-row">
                <dt>{t('viewer.pixel.celsius')}</dt>
                <dd className="pixel-value">{`${number(toCelsius(value), digits)} ${t('viewer.pixel.celsiusUnit')}`}</dd>
              </div>
            )}
          </dl>
        )}
        <p className="pixel-source">{t('viewer.pixel.source')}</p>
      </CardBody>
    </Card>
  );
}
